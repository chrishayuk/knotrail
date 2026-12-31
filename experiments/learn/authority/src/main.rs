//! Independent alpha client. No synthesis, policy inference or second store.
use knotrail::{ordered2::*, Id, Pin};
use knotrail_learn::{
    evidence::Permissions,
    history::{Decision, Evidence, History},
};
use serde::Deserialize;
use serde_json::{json, Value as J};
use std::{collections::BTreeMap, hint::black_box, path::Path, time::Instant};
type R<T> = Result<T, Box<dyn std::error::Error>>;
fn hex(pin: Pin) -> String {
    pin.iter().map(|n| format!("{n:02x}")).collect()
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    parent: Option<String>,
    nodes: Vec<(Id, String, BTreeMap<String, J>)>,
    events: Vec<Event>,
}
#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase", deny_unknown_fields)]
enum Event {
    Acquire {
        id: Id,
        subject: Id,
        evidence: Vec<(Id, Option<String>)>,
        parents: Vec<Id>,
        offers: Vec<Id>,
        complete: bool,
        reason: String,
    },
    Qualify {
        id: Id,
        acquisition: Id,
        evidence: Vec<(Id, Option<String>)>,
        scope: String,
        execute: bool,
        promote: bool,
        complete: bool,
        reason: String,
    },
    Revoke {
        id: Id,
        target: Id,
        finding: Id,
        reason: String,
    },
}
impl Event {
    fn decision(self) -> (Id, Decision) {
        let ev = |v: Vec<(Id, Option<String>)>| {
            v.into_iter()
                .map(|(node, group)| Evidence { node, group })
                .collect()
        };
        match self {
            Self::Acquire {
                id,
                subject,
                evidence,
                parents,
                offers,
                complete,
                reason,
            } => (
                id,
                Decision::Acquire {
                    subject,
                    evidence: ev(evidence),
                    parents,
                    offers,
                    complete,
                    reason,
                },
            ),
            Self::Qualify {
                id,
                acquisition,
                evidence,
                scope,
                execute,
                promote,
                complete,
                reason,
            } => (
                id,
                Decision::Qualify {
                    acquisition,
                    evidence: ev(evidence),
                    scope,
                    permissions: Permissions { execute, promote },
                    complete,
                    reason,
                },
            ),
            Self::Revoke {
                id,
                target,
                finding,
                reason,
            } => (
                id,
                Decision::Revoke {
                    target,
                    finding,
                    reason,
                },
            ),
        }
    }
}
fn scalar(v: &J) -> R<Value<'_>> {
    Ok(match v {
        J::Bool(b) => Value::Bool(*b),
        J::String(s) => Value::Text(s),
        J::Number(i) => Value::Int(i.as_i64().ok_or("integer")?),
        _ => return Err("scalar fields only".into()),
    })
}
fn record(r: Record<'_>) -> J {
    let fields: BTreeMap<_, _> = r
        .properties()
        .map(|(k, v)| {
            (
                k,
                match v {
                    Value::Int(i) => json!(i),
                    Value::Text(t) => json!(t),
                    Value::Bool(b) => json!(b),
                    Value::Uint(u) => json!(u),
                    x => json!(format!("{x:?}")),
                },
            )
        })
        .collect();
    json!([r.label, fields])
}
fn audit(s: &Store<'_>, p: Pin) -> R<J> {
    let h = History::open(s, p)?;
    let g = Graph::open(s, p)?;
    let mut out = vec![];
    for e in h.entries() {
        let old = Graph::open(s, e.input)?;
        let uses = g
            .row(e.id)?
            .uses()
            .iter()
            .map(|u| -> R<_> {
                Ok(json!([
                    u.id,
                    record(u.record),
                    u.target,
                    record(old.get(u.target)?.record)
                ]))
            })
            .collect::<R<Vec<_>>>()?;
        let mut row = json!({"id":e.id,"input":hex(e.input),"revision":hex(e.revision),"revoked":e.invalidated.map(hex),"record":record(g.get(e.id)?.record),"uses":uses});
        if let Decision::Qualify {
            acquisition, scope, ..
        } = &e.decision
        {
            row["independence"] = json!(format!("{:?}", h.independence(e.id)?));
            row["current"] = json!(h
                .standing(*acquisition, scope)
                .map(|x| [x.execute, x.promote]));
        }
        out.push(row);
    }
    Ok(json!({"head":hex(p),"entries":out}))
}
fn write(f: &mut Repository, branch: &str, r: Request) -> R<Pin> {
    let mut s = f.load(Verify::Now)?;
    let parent = f.head(branch)?;
    if parent.map(hex) != r.parent {
        return Err("stale parent".into());
    }
    let mut p = parent;
    if !r.nodes.is_empty() {
        let mut edits = vec![];
        for (id, label, fields) in r.nodes {
            if let Some(pin) = parent {
                if Graph::open(&s, pin)?.occurrence(id)?.is_some() {
                    return Err("producer collision".into());
                }
            }
            let props = fields
                .iter()
                .map(|(k, v)| Ok((k.as_str(), scalar(v)?)))
                .collect::<R<Vec<_>>>()?;
            edits.push(Edit::PutNode(id, Body::new(&label, id, &props)?));
        }
        let c = commit(&s, parent.as_slice(), &edits)?;
        p = Some(c.clone().admit(&mut s)?);
        f.publish(branch, &c, &[])?;
    }
    let mut p = p.ok_or("empty graph")?;
    for event in r.events {
        let (id, d) = event.decision();
        let c = History::open(&s, p)?.append(&s, id, id.checked_mul(1000).ok_or("id")?, &d)?;
        p = c.clone().admit(&mut s)?;
        f.publish(branch, &c, &[])?;
    }
    Ok(p)
}
fn median(mut measure: impl FnMut() -> R<u64>) -> R<u64> {
    let mut times = vec![];
    for _ in 0..9 {
        times.push(measure()?)
    }
    times.sort();
    Ok(times[4])
}
fn main() -> R<()> {
    let args: Vec<_> = std::env::args().collect();
    let path = Path::new(&args[2]);
    let branch = &args[3];
    let mut f = if args[1] == "create" {
        Repository::create(path, Durability::Device)?
    } else {
        Repository::open(path, Durability::Device)?
    };
    let output = match args[1].as_str() {
        "create" | "append" => json!(hex(write(
            &mut f,
            branch,
            serde_json::from_reader(std::io::stdin())?
        )?)),
        "audit" => audit(&f.load(Verify::Now)?, f.head(branch)?.ok_or("head")?)?,
        "measure" => {
            let p = f.head(branch)?.ok_or("head")?;
            let s = f.load(Verify::Now)?;
            let g = Graph::open(&s, p)?;
            let n: Id = args[4].parse()?;
            let open = median(|| {
                let t = Instant::now();
                black_box(Graph::open(&s, p)?);
                Ok(t.elapsed().as_nanos() as u64)
            })?;
            let history = median(|| {
                let t = Instant::now();
                black_box(History::open(&s, p)?);
                Ok(t.elapsed().as_nanos() as u64)
            })?;
            let read = median(|| {
                let t = Instant::now();
                for _ in 0..10000 {
                    black_box(g.row(black_box(n))?);
                }
                Ok(t.elapsed().as_nanos() as u64)
            })?;
            json!({"graph_open_ns":open,"history_ns":history,"row_10k_ns":read,"events":History::open(&s,p)?.entries().count()})
        }
        _ => return Err("mode".into()),
    };
    println!("{output}");
    Ok(())
}
