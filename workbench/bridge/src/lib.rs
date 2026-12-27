//! In-process adapter. Every request operates on a pinned immutable publication.
use knotrail::{cypher, journal::Journal, pin, snapshot::*, visit, Error, Id, Pin, Projection};
use serde_json::{json, Value};
use std::{
    ffi::{c_char, CStr, CString},
    fs,
    io::{Read, Write},
    path::Path,
    time::Instant,
};

type Result<T> = std::result::Result<T, String>;
const LIMIT: usize = 512 * 1024;
const HISTORY: usize = 64;
/// The operation that leaves the open snapshot alone.
const LIVE: &str = "live";
const DEMO: &[u8] = include_bytes!("../../Fixtures/grid.ktr");
fn checked<T, E: std::fmt::Debug>(v: std::result::Result<T, E>) -> Result<T> {
    v.map_err(|e| format!("{e:?}"))
}
fn hex(root: Pin) -> String {
    root.iter().map(|b| format!("{b:02x}")).collect()
}
fn view(bytes: &[u8]) -> Result<Snapshot<'_>> {
    let g = checked(Snapshot::open(bytes, pin(bytes), LIMIT))?;
    let (n, e) = g.counts();
    if n == 0 || n > 512 || e > 4096 {
        return Err("Workbench accepts 1–512 nodes and up to 4096 uses".into());
    }
    Ok(g)
}
fn string<'a>(q: &'a Value, name: &str) -> Result<&'a str> {
    q[name].as_str().ok_or_else(|| format!("Missing {name}"))
}
/// Run one command on a live graph. The directory holds all of its state, so
/// the command line and this app can take turns on the same graph.
fn live(q: &Value) -> Result<Value> {
    let arguments: Vec<&str> = q["arguments"]
        .as_array()
        .and_then(|all| all.iter().map(Value::as_str).collect())
        .ok_or("Missing arguments")?;
    knotrail_cli::live::run(&arguments)
}
fn number(q: &Value, name: &str) -> Result<u64> {
    checked(string(q, name)?.parse())
}
fn node(n: Node<'_>) -> Value {
    json!({"id":n.id.to_string(),"label":n.label,"origin":n.origin.to_string(),"value":n.value.to_string()})
}
// Logical layering is derived from the verified graph, never from display labels.
fn layers(g: Snapshot<'_>) -> Result<Vec<Vec<usize>>> {
    let ids: Vec<_> = g.nodes().map(|n| n.id).collect();
    let mut degrees = Vec::new();
    for &id in &ids {
        degrees.push(checked(g.incoming(id))?.filter(|u| u.source != id).count());
    }
    let mut ready: Vec<_> = (0..ids.len()).filter(|&i| degrees[i] == 0).collect();
    let mut output = vec![];
    while !ready.is_empty() {
        let mut next = vec![];
        for &i in &ready {
            for edge in checked(g.row(ids[i]))?.uses() {
                let j = checked(ids.binary_search(&edge.edge.target))?;
                if i != j {
                    degrees[j] -= 1;
                    if degrees[j] == 0 {
                        next.push(j)
                    }
                }
            }
        }
        output.push(ready);
        next.sort_unstable();
        ready = next;
    }
    Ok(if degrees.iter().any(|&n| n != 0) {
        vec![]
    } else {
        output
    })
}
fn describe(bytes: &[u8]) -> Result<Value> {
    let g = view(bytes)?;
    let mut nodes = vec![];
    for n in g.nodes() {
        let mut v = node(n);
        v["edges"]=Value::Array(checked(g.row(n.id))?.uses().map(|u|{
            let e=u.edge;
            json!({"target":e.target.to_string(),"role":e.role,"port":e.port,"weight":e.weight.to_string(),"origin":e.origin.to_string()})
        }).collect());
        v["incoming"] = Value::Array(
            checked(g.incoming(n.id))?
                .map(|u| json!({"id":u.source.to_string(),"slot":u.slot}))
                .collect(),
        );
        nodes.push(v);
    }
    let (n, e) = g.counts();
    Ok(
        json!({"root":hex(g.root()),"parent":hex(g.parent()),"nodes":nodes,"columns":layers(g)?,"edges":e,"bytes":bytes.len(),
        "directory":20*n+12,"forward":8*e,"reverse":8*e,"records":48*(n+e)}),
    )
}
fn query(g: Snapshot<'_>, q: &Value) -> Result<Value> {
    let budget = number(q, "budget")?;
    if budget > 100_000 {
        return Err("Visit limit exceeds 100,000".into());
    }
    let r = checked(checked(cypher::parse(string(q, "text")?))?.inspect(g, budget as usize))?;
    let values = match r.result {
        Projection::Ids(ids) => ids.iter().map(|x| x.to_string()).collect::<Vec<_>>(),
        Projection::Nodes(nodes) => nodes.into_iter().map(|n| node(n).to_string()).collect(),
        Projection::Count(n) => vec![n.to_string()],
    };
    Ok(json!({"root":hex(g.root()),"visits":r.visits,"results":values}))
}
fn trace(g: Snapshot<'_>, start: Id) -> Result<Value> {
    let mut lines = Vec::new();
    let mut visited = 0;
    checked(visit(
        &[start],
        Some(1.0),
        |n| g.row(n),
        |u| u.edge.target,
        |s, a, b, w| {
            if !w.is_finite() {
                return Err(Error::Invalid);
            }
            if visited == 4096 {
                return Err(Error::Limit);
            }
            visited += 1;
            let mut path = format!("#{s}  [{} · {}] → #{}", a.slot, a.edge.role, a.edge.target);
            if let Some(next) = b {
                path.push_str(&format!(
                    "  [{} · {}] → #{}",
                    next.slot, next.edge.role, next.edge.target
                ))
            }
            lines.push(format!("{path}    × {w}"));
            Ok(())
        },
    ))?;
    Ok(json!({"root":hex(g.root()),"visits":visited,"results":lines}))
}
/// Each entry owns immutable bytes. Earlier reads cannot observe later edits.
pub struct KtSession {
    history: Vec<Vec<u8>>,
    active: usize,
}
impl KtSession {
    fn replace(&mut self, history: Vec<Vec<u8>>) -> Result<()> {
        if history.is_empty() || history.len() > HISTORY {
            return Err("Invalid history length".into());
        }
        for bytes in &history {
            view(bytes)?;
        }
        self.active = history.len() - 1;
        self.history = history;
        Ok(())
    }
    fn open(&mut self, path: &Path) -> Result<()> {
        if !checked(fs::metadata(path))?.is_file() {
            return Err("Expected a regular file".into());
        }
        let mut data = vec![];
        checked(
            checked(fs::File::open(path))?
                .take(LIMIT as u64 + 1)
                .read_to_end(&mut data),
        )?;
        self.replace(vec![data])
    }
    fn journal(&mut self, path: &Path) -> Result<()> {
        let mut db = checked(Journal::read_only(path, LIMIT))?;
        let mut root = checked(db.head())?;
        checked(db.audit(root, HISTORY))?;
        let mut history = vec![];
        while root != [0; 32] {
            if history.len() == HISTORY {
                return Err("History limit".into());
            }
            let b = checked(db.read(root))?;
            root = view(&b)?.parent();
            history.push(b);
        }
        history.reverse();
        self.replace(history)
    }
    fn call(&mut self, q: &Value) -> Result<Value> {
        if q["op"] == LIVE {
            return live(q);
        }
        let bytes = &self.history[self.active];
        let g = view(bytes)?;
        let op = string(q, "op")?;
        if !matches!(op, "open" | "journal" | "demo" | "state")
            && string(q, "root")? != hex(g.root())
        {
            return Err("Stale selection".into());
        }
        match op {
            "changes" => {
                let i = checked(usize::try_from(number(q, "index")?))?;
                let other = view(self.history.get(i).ok_or("Missing revision")?)?;
                let mut results = vec![];
                let mut visited = 0;
                for n in g.nodes() {
                    if other.get(n.id) != Ok(n) {
                        results.push(format!("Node #{} changed or missing", n.id));
                    }
                    let before: Vec<_> = other
                        .row(n.id)
                        .map(|r| r.uses().collect())
                        .unwrap_or_default();
                    let after: Vec<_> = checked(g.row(n.id))?.uses().collect();
                    for slot in 0..before.len().max(after.len()) {
                        visited += 1;
                        let a = before.get(slot);
                        let b = after.get(slot);
                        if a != b
                            || a.map(|v| v.edge.weight.to_bits())
                                != b.map(|v| v.edge.weight.to_bits())
                        {
                            let label = |u: Option<&Use>| {
                                u.map(|x| {
                                    format!(
                                        "{} → #{} • port {} × {} • origin {}",
                                        x.edge.role,
                                        x.edge.target,
                                        x.edge.port,
                                        x.edge.weight,
                                        x.edge.origin
                                    )
                                })
                                .unwrap_or_else(|| "absent".into())
                            };
                            results.push(format!(
                                "#{} [{}]   {}  ⇒  {}",
                                n.id,
                                slot,
                                label(a),
                                label(b)
                            ));
                        }
                    }
                }
                for n in other.nodes() {
                    if g.get(n.id).is_err() {
                        results.push(format!(
                            "Removed #{} with {} outgoing uses",
                            n.id,
                            checked(other.row(n.id))?.uses().count()
                        ));
                    }
                }
                return Ok(json!({"root":hex(g.root()),"results":results,"visits":visited}));
            }
            "query" => return query(g, q),
            "trace" => return trace(g, number(q, "source")?),
            "open" => self.open(Path::new(string(q, "path")?))?,
            "journal" => self.journal(Path::new(string(q, "path")?))?,
            "demo" => self.replace(vec![DEMO.to_vec()])?,
            "save" => {
                let mut f = checked(fs::File::create_new(string(q, "path")?))?;
                checked(f.write_all(bytes))?;
                checked(f.sync_all())?;
            }
            "select" => {
                let i = checked(usize::try_from(number(q, "index")?))?;
                if i >= self.history.len() {
                    return Err("Unknown revision".into());
                }
                self.active = i;
            }
            "edit" => {
                if self.active + 1 != self.history.len() || self.history.len() >= HISTORY {
                    return Err("Edit the latest revision within the history limit".into());
                }
                let b = checked(g.repoint(
                    number(q, "source")?,
                    checked(number(q, "slot")?.try_into())?,
                    number(q, "target")?,
                    LIMIT,
                ))?;
                self.history.push(b);
                self.active += 1;
            }
            "state" => {}
            _ => return Err("Unknown operation".into()),
        }
        let roots = self.history.iter().map(|b| hex(pin(b))).collect::<Vec<_>>();
        Ok(
            json!({"graph":describe(&self.history[self.active])?,"roots":roots,"active":self.active}),
        )
    }
}
/// Allocate a session with a small, deterministic example.
#[no_mangle]
pub extern "C" fn kt_new() -> *mut KtSession {
    Box::into_raw(Box::new(KtSession {
        history: vec![DEMO.to_vec()],
        active: 0,
    }))
}
/// # Safety
/// Pass one live exclusive session returned by kt_new and a terminated UTF-8
/// request for this call. Never overlap calls. Free the response once.
#[no_mangle]
pub unsafe extern "C" fn kt_request(session: *mut KtSession, req: *const c_char) -> *mut c_char {
    let start = Instant::now();
    let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| -> Result<Value> {
        if session.is_null() || req.is_null() {
            return Err("Null request".into());
        }
        let raw = unsafe { CStr::from_ptr(req) }.to_bytes();
        if raw.len() > 32_768 {
            return Err("Request exceeds 32 KiB".into());
        }
        let q = checked(serde_json::from_slice(raw))?;
        unsafe { &mut *session }.call(&q)
    }));
    let mut reply = match outcome {
        Ok(Ok(v)) => v,
        Ok(Err(e)) => json!({"error":e}),
        Err(_) => json!({"error":"Rust bridge failure"}),
    };
    reply["micros"] = json!(start.elapsed().as_micros() as u64);
    CString::new(reply.to_string()).unwrap().into_raw()
}
/// # Safety
/// Release exactly one live allocation returned by kt_request.
#[no_mangle]
pub unsafe extern "C" fn kt_free(reply: *mut c_char) {
    if !reply.is_null() {
        drop(unsafe { CString::from_raw(reply) })
    }
}
/// # Safety
/// Release one session returned by kt_new once, after the last request.
#[no_mangle]
pub unsafe extern "C" fn kt_drop(handle: *mut KtSession) {
    if !handle.is_null() {
        drop(unsafe { Box::from_raw(handle) })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn journal_reads_are_pinned_and_corrupt_open_retains_last_view() {
        let dir = std::env::temp_dir().join(format!("knotrail-bridge-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let file = dir.join("test.db");
        let mut db = Journal::open(&file, LIMIT).unwrap();
        let a = db.publish([0; 32], DEMO).unwrap();
        let other = view(DEMO).unwrap().repoint(1, 1, 5, LIMIT).unwrap();
        let b = db.publish(a, &other).unwrap();
        drop(db);
        let mut s = KtSession {
            history: vec![DEMO.to_vec()],
            active: 0,
        };
        s.journal(&file).unwrap();
        assert_eq!(s.active, 1);
        assert_eq!(s.history[1], other);
        assert!(s.open(&file).is_err());
        assert_eq!(s.active, 1);
        assert_eq!(s.history[1], other);
        let prev = s
            .call(&json!({"op":"select","index":"0","root":hex(b)}))
            .unwrap();
        assert_eq!(prev["graph"]["root"], hex(a));
        assert!(s
            .call(&json!({"op":"edit","root":hex(a),"source":"1","slot":"1","target":"5"}))
            .is_err());
        assert_eq!(Journal::read_only(&file, LIMIT).unwrap().head().unwrap(), b);
        fs::remove_dir_all(dir).unwrap();
    }
}
