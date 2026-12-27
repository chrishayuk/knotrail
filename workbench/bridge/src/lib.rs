//! In-process adapter. Every request operates on a commit that never changes.
use knotrail::{
    ordered2::{commit, diff, Commit, Durability, Graph, Occurrence, Outgoing, Repository, Store},
    visit, Id, Pin,
};
use knotrail_cli::{
    answer::{self, declaration, number, occurrence, summary, unreadable, usage},
    change::{create, grid, Repoint, MAIN},
    checked, hex,
    repository::{present, Opened},
    Result, CAP,
};
use serde_json::{json, Value};
use std::{
    collections::BTreeMap,
    ffi::{c_char, CStr, CString},
    path::Path,
    time::Instant,
};

const OCCURRENCES: u64 = 512;
const USES: u64 = 4096;
const HISTORY: usize = 64;
const CONTRIBUTIONS: usize = 4096;
const ABSENT: &str = "absent";
/// The operation that leaves the open repository alone.
const LIVE: &str = "live";

fn string<'a>(q: &'a Value, name: &str) -> Result<&'a str> {
    q[name].as_str().ok_or_else(|| format!("missing {name}"))
}
/// Run one command on a live graph. The directory holds all of its state, so
/// the command line and this app can take turns on the same graph.
fn live(q: &Value) -> Result<Value> {
    let arguments: Vec<&str> = q["arguments"]
        .as_array()
        .and_then(|all| all.iter().map(Value::as_str).collect())
        .ok_or("missing arguments")?;
    knotrail_cli::live::run(&arguments)
}
/// Refuse what is too large to draw.
fn small<'a>(store: &'a Store<'a>, commit: Pin) -> Result<Graph<'a>> {
    let graph = Graph::open(store, commit).map_err(unreadable(commit))?;
    let (occurrences, uses) = graph.counts().map_err(unreadable(commit))?;
    if !(1..=OCCURRENCES).contains(&occurrences) || uses > USES {
        return Err(format!(
            "Workbench shows 1 to {OCCURRENCES} occurrences and at most {USES} uses, \
             and commit {} has {occurrences} and {uses}",
            hex(commit)
        ));
    }
    Ok(graph)
}
/// Logical layering is derived from the verified graph, never from display
/// labels. Nothing if there is a cycle.
fn layers(nodes: &[Occurrence<'_>], rows: &[Vec<Outgoing<'_>>]) -> Result<Vec<Vec<usize>>> {
    let place = |id: Id| checked(nodes.binary_search_by_key(&id, |node| node.id));
    let mut targets = vec![];
    let mut degrees = vec![0; nodes.len()];
    for (i, row) in rows.iter().enumerate() {
        let mut leads = vec![];
        for edge in row {
            let j = place(edge.target).map_err(|_| "a use leads nowhere")?;
            if i != j {
                degrees[j] += 1;
                leads.push(j);
            }
        }
        targets.push(leads);
    }
    let mut ready: Vec<usize> = (0..nodes.len()).filter(|&i| degrees[i] == 0).collect();
    let mut columns = vec![];
    while !ready.is_empty() {
        let mut next = vec![];
        for j in ready.iter().flat_map(|&i| &targets[i]) {
            degrees[*j] -= 1;
            if degrees[*j] == 0 {
                next.push(*j);
            }
        }
        columns.push(ready);
        next.sort_unstable();
        ready = next;
    }
    let is_cyclic = degrees.iter().any(|&left| left != 0);
    Ok(if is_cyclic { vec![] } else { columns })
}
/// The commit with everything that is drawn.
fn describe(graph: &Graph<'_>) -> Result<Value> {
    let unread = unreadable(graph.commit());
    let nodes = graph.nodes().map_err(&unread)?;
    let mut rows = vec![];
    let mut read_by: BTreeMap<Id, Vec<Value>> = BTreeMap::new();
    for node in &nodes {
        let row = graph.row(node.id).map_err(&unread)?.uses().to_vec();
        for edge in &row {
            read_by.entry(edge.target).or_default().push(usage(edge));
        }
        rows.push(row);
    }
    let shown = nodes.iter().zip(&rows).map(|(node, row)| {
        let mut shown = occurrence(node);
        shown["edges"] = row.iter().map(usage).collect();
        shown["read_by"] = read_by.remove(&node.id).unwrap_or_default().into();
        shown
    });
    let shown: Vec<Value> = shown.collect();
    let mut found = summary(graph)?;
    found["nodes"] = shown.into();
    found["columns"] = json!(layers(&nodes, &rows)?);
    Ok(found)
}
/// Direct uses and those of the second hop, with their products.
fn trace(graph: &Graph<'_>, start: Id) -> Result<Value> {
    present(graph, start)?;
    let mut lines = vec![];
    visit(
        &[start],
        Some(1.0),
        |id| graph.row(id).map_err(unreadable(graph.commit())),
        |edge| edge.target,
        |start, first: Outgoing<'_>, second, weight| {
            if !weight.is_finite() {
                return Err(format!("the products from {start} are too large to add"));
            }
            if lines.len() == CONTRIBUTIONS {
                return Err(format!(
                    "the trace has more than {CONTRIBUTIONS} contributions"
                ));
            }
            let hop = |edge: Outgoing<'_>| {
                format!(
                    "  [{} · {}] → #{}",
                    edge.slot, edge.record.label, edge.target
                )
            };
            let second = second.map(hop).unwrap_or_default();
            lines.push(format!("#{start}{}{second}    × {weight}", hop(first)));
            Ok(())
        },
    )?;
    Ok(json!({"commit": hex(graph.commit()), "lines": lines}))
}
/// What is declared differently, one line for each occurrence and use.
fn changes(before: &Graph<'_>, after: &Graph<'_>) -> Result<Value> {
    let found = diff(before, after).map_err(unreadable(after.commit()))?;
    let node = |node: Option<Occurrence<'_>>| {
        node.map_or(ABSENT.into(), |node| declared(&declaration(node.record)))
    };
    let edge = |edge: Option<Outgoing<'_>>| {
        edge.map_or(ABSENT.into(), |edge| {
            format!(
                "#{} [{}] → #{} • port {} × {} • {}",
                edge.owner,
                edge.slot,
                edge.target,
                edge.port,
                edge.weight,
                declared(&declaration(edge.record))
            )
        })
    };
    let nodes = found.nodes.iter().map(|change| {
        let (before, after) = (node(change.before), node(change.after));
        format!("Occurrence #{}   {before}  ⇒  {after}", change.id)
    });
    let edges = found.edges.iter().map(|change| {
        let (before, after) = (edge(change.before), edge(change.after));
        format!("Use {}   {before}  ⇒  {after}", change.id)
    });
    let lines: Vec<String> = nodes.chain(edges).collect();
    Ok(json!({"commit": hex(after.commit()), "lines": lines}))
}
fn declared(record: &Value) -> String {
    let plain = |value: &Value| value.as_str().map_or(value.to_string(), String::from);
    let mut told = vec![
        plain(&record["label"]),
        format!("origin {}", plain(&record["origin"])),
    ];
    for property in record["properties"].as_array().into_iter().flatten() {
        let (name, value) = (plain(&property["name"]), plain(&property["value"]));
        told.push(format!("{name} {value}"));
    }
    told.join(" • ")
}
/// Where a history was read from.
struct Source {
    file: String,
    branch: String,
    branches: Vec<String>,
}
/// A copy that is only good if the branch is where it was. Somebody can publish
/// after the caller looked.
fn copied(from: &Repository, to: &Path, branch: &str, known: Pin) -> Result<Repository> {
    let unsaved = |e| format!("{} cannot be saved: {e}", to.display());
    let copy = from.backup(to).map_err(unsaved)?;
    if copy.head(branch).map_err(unsaved)? != Some(known) {
        return Err(format!(
            "branch {branch} moved while it was saved, so {} has a later commit than the one \
             shown. Open the repository again",
            to.display()
        ));
    }
    Ok(copy)
}
/// One branch in memory with what was edited here. Nothing is written until it
/// is saved, and then to a new file.
pub struct KtSession {
    store: Store<'static>,
    /// Commits, each after its first parent.
    history: Vec<Pin>,
    active: usize,
    /// None for the example.
    source: Option<Source>,
    /// Commits at the end of the history that no file has.
    made: Vec<Commit>,
}
impl KtSession {
    fn demo() -> Result<Self> {
        let mut store = Store::new();
        let first = grid(&store)?;
        checked(first.clone().admit(&mut store))?;
        Ok(Self {
            store,
            history: vec![first.pin()],
            active: 0,
            source: None,
            made: vec![first],
        })
    }
    /// The last commit of a branch and those before it. Without a name it is
    /// main, or the only branch.
    fn open(file: &str, branch: Option<&str>) -> Result<Self> {
        let opened = Opened::read(file)?;
        let branches: Vec<String> = opened.branches().map(String::from).collect();
        let branch = branch.map(String::from).or_else(|| match &branches[..] {
            [only] => Some(only.clone()),
            all => all
                .iter()
                .find(|name| *name == MAIN)
                .or(all.first())
                .cloned(),
        });
        let branch = branch.ok_or_else(|| format!("{file} has no commits yet"))?;
        let mut next = opened.tip(&branch);
        if next.is_none() {
            return Err(format!("{file} has no branch {branch}"));
        }
        let store = opened.into_store();
        if store.size().1 > CAP {
            return Err(format!("Workbench opens at most {CAP} bytes of commits"));
        }
        let mut history = vec![];
        while let Some(commit) = next {
            if history.len() == HISTORY {
                return Err(format!(
                    "Workbench shows at most {HISTORY} commits of a branch"
                ));
            }
            let parents = small(&store, commit)?.parents();
            history.push(commit);
            next = parents.map_err(unreadable(commit))?.first().copied();
        }
        history.reverse();
        Ok(Self {
            store,
            active: history.len() - 1,
            history,
            source: Some(Source {
                file: file.into(),
                branch,
                branches,
            }),
            made: vec![],
        })
    }
    /// Everything that was opened and every edit since, in a new repository.
    fn save(&self, to: &str) -> Result<()> {
        let to = Path::new(to);
        let unsaved = |e| format!("{} cannot be saved: {e}", to.display());
        let (mut repository, branch) = match &self.source {
            None => (create(to)?, MAIN),
            Some(Source { file, branch, .. }) => {
                let from = Repository::open(Path::new(file), Durability::Device);
                let from = from.map_err(unsaved)?;
                let known = self.history[self.history.len() - self.made.len() - 1];
                if from.head(branch).map_err(unsaved)? != Some(known) {
                    return Err(format!(
                        "branch {branch} of {file} has moved since it was opened. Open it again"
                    ));
                }
                (copied(&from, to, branch, known)?, branch.as_str())
            }
        };
        for made in &self.made {
            repository.publish(branch, made, &[]).map_err(unsaved)?;
        }
        Ok(())
    }
    fn edit(&mut self, q: &Value) -> Result<()> {
        if self.active + 1 != self.history.len() {
            return Err("only the latest commit can be edited".into());
        }
        if self.history.len() >= HISTORY {
            return Err(format!("Workbench keeps at most {HISTORY} commits"));
        }
        let parent = self.history[self.active];
        let edit = Repoint {
            source: string(q, "source")?,
            slot: string(q, "slot")?,
            target: string(q, "target")?,
        };
        let edit = edit.edit(&small(&self.store, parent)?)?;
        let made = checked(commit(&self.store, &[parent], &[edit]))?;
        checked(made.clone().admit(&mut self.store))?;
        self.history.push(made.pin());
        self.made.push(made);
        self.active += 1;
        Ok(())
    }
    /// The place of a commit in the history.
    fn place(&self, q: &Value) -> Result<usize> {
        let index = number(string(q, "index")?, "a place in the history")?;
        match index < self.history.len() {
            true => Ok(index),
            false => Err(format!("there is no commit {index} in the history")),
        }
    }
    fn state(&self) -> Result<Value> {
        let mut graph = describe(&small(&self.store, self.history[self.active])?)?;
        let (objects, bytes) = self.store.size();
        graph["objects"] = json!(objects);
        graph["bytes"] = json!(bytes);
        let commits: Vec<String> = self.history.iter().copied().map(hex).collect();
        let (branch, branches) = match &self.source {
            None => (MAIN, vec![MAIN]),
            Some(source) => (
                source.branch.as_str(),
                source.branches.iter().map(String::as_str).collect(),
            ),
        };
        Ok(json!({
            "graph": graph,
            "commits": commits,
            "active": self.active,
            "branch": branch,
            "branches": branches,
        }))
    }
    fn call(&mut self, q: &Value) -> Result<Value> {
        let op = string(q, "op")?;
        // These do not depend on what is shown.
        match op {
            LIVE => return live(q),
            "state" => return self.state(),
            "demo" => {
                *self = Self::demo()?;
                return self.state();
            }
            "open" => {
                *self = Self::open(string(q, "path")?, q["branch"].as_str())?;
                return self.state();
            }
            _ => {}
        }
        let shown = self.history[self.active];
        if !string(q, "commit")?.eq_ignore_ascii_case(&hex(shown)) {
            return Err("another commit is shown now".into());
        }
        let graph = small(&self.store, shown)?;
        match op {
            "query" => return answer::query(&graph, string(q, "visits")?, string(q, "text")?),
            "trace" => return trace(&graph, number(string(q, "source")?, "an ID")?),
            "changes" => {
                let other = small(&self.store, self.history[self.place(q)?])?;
                return changes(&other, &graph);
            }
            "branch" => {
                let source = self.source.as_ref();
                let file = &source.ok_or("the example has one branch")?.file;
                *self = Self::open(file, Some(string(q, "name")?))?;
            }
            "save" => self.save(string(q, "path")?)?,
            "select" => self.active = self.place(q)?,
            "edit" => self.edit(q)?,
            _ => return Err(format!("there is no operation {op}")),
        }
        self.state()
    }
}
/// Allocate a session with a small, deterministic example. Null if that fails,
/// which every request then refuses.
#[no_mangle]
pub extern "C" fn kt_new() -> *mut KtSession {
    match KtSession::demo() {
        Ok(session) => Box::into_raw(Box::new(session)),
        Err(_) => std::ptr::null_mut(),
    }
}
/// # Safety
/// Pass one live exclusive session returned by kt_new and a terminated UTF-8
/// request for this call. Never overlap calls. Free the response once.
#[no_mangle]
pub unsafe extern "C" fn kt_request(session: *mut KtSession, req: *const c_char) -> *mut c_char {
    let start = Instant::now();
    let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| -> Result<Value> {
        if session.is_null() || req.is_null() {
            return Err("there is no request".into());
        }
        let raw = unsafe { CStr::from_ptr(req) }.to_bytes();
        if raw.len() > 32_768 {
            return Err("a request may have at most 32 KiB".into());
        }
        let q = checked(serde_json::from_slice(raw))?;
        unsafe { &mut *session }.call(&q)
    }));
    let mut reply = match outcome {
        Ok(Ok(v)) => v,
        Ok(Err(e)) => json!({"error":e}),
        Err(_) => json!({"error":"the Rust bridge failed"}),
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
mod tests;
