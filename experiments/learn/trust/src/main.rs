//! Native trust automata. No alpha API or second graph store.
#![forbid(unsafe_code)]
use knotrail::{ordered2::*, Id, Pin};
use serde_json::{json, Value as J};
use std::path::Path;
mod fixture;
mod fork;
mod run;
mod train;
type R<T> = Result<T, Box<dyn std::error::Error>>;
const T: usize = 18;
const START: Id = 9; // PP, age zero
const POLICIES: [&str; 8] = [
    "Never",
    "Always",
    "Last",
    "Strict",
    "Learn",
    "Probe",
    "Immediate",
    "Impute",
];
const DOMAINS: [&str; 3] = ["Move", "Symbol", "Arithmetic"];
const PANELS: [&str; 8] = [
    "Stable",
    "Reversal",
    "Permanent",
    "Split",
    "Silent",
    "Pulse",
    "Permissions",
    "Expensive",
];
const BRANCH: &str = "trust";
fn check(ok: bool, msg: &'static str) -> R<()> {
    if !ok {
        return Err(msg.into());
    }
    Ok(())
}
fn hex(p: Pin) -> String {
    p.iter().map(|x| format!("{x:02x}")).collect()
}

#[derive(Default)]
struct Write(Vec<Edit>);
impl Write {
    fn node(&mut self, id: Id, label: &str, props: &[(&str, i64)], row: &[(&str, Id)]) -> R<()> {
        let values = props
            .iter()
            .map(|(k, v)| (*k, Value::Int(*v)))
            .collect::<Vec<_>>();
        self.0
            .push(Edit::PutNode(id, Body::new(label, id, &values)?));
        if !row.is_empty() {
            check(row.len() < 2048, "oversized row")?;
            let mut edges = Vec::new();
            for (index, (role, target)) in row.iter().enumerate() {
                let eid = 1_000_000 + id * 2048 + index as u64;
                edges.push(EdgeDecl {
                    id: eid,
                    port: 0,
                    weight: 1.0,
                    target: *target,
                    body: Body::new(role, eid, &[])?,
                });
            }
            self.0.push(Edit::SetRow(id, edges));
        }
        Ok(())
    }
}
fn prop(r: Record<'_>, key: &str) -> R<i64> {
    match r.get(key) {
        Some(Value::Int(i)) => Ok(i),
        _ => Err(format!("missing property {key}").into()),
    }
}
fn edge(g: &Graph<'_>, id: Id, slot: usize, label: &str) -> R<Id> {
    let row = g.row(id)?;
    let e = row.uses().get(slot).ok_or("unknown slot")?;
    check(e.record.label == label, "edge role mismatch")?;
    Ok(e.target)
}
fn next(g: &Graph<'_>, id: Id, signal: usize) -> R<Id> {
    edge(g, id, signal, ["Idle", "Missing", "Bad", "Good"][signal])
}

fn append(repo: &mut Repository, s: &mut Store<'_>, parent: Option<Pin>, edits: &Write) -> R<Pin> {
    check(repo.head(BRANCH)? == parent, "stale parent")?;
    let c = commit(s, parent.as_slice(), &edits.0)?;
    let p = c.clone().admit(s)?;
    repo.publish(BRANCH, &c, &[])?;
    Ok(p)
}
fn build(file: &Path) -> R<Pin> {
    let mut repo = Repository::create(file, Durability::Device)?;
    let mut s = repo.load(Verify::Now)?;
    let first = append(&mut repo, &mut s, None, &fixture::foundation()?)?;
    let fitted = train::fit(&Graph::open(&s, first)?)?;
    let trained = append(&mut repo, &mut s, Some(first), &fitted)?;
    let challenge = append(&mut repo, &mut s, Some(trained), &fixture::challenge()?)?;
    let (events, _) = run::score(&Graph::open(&s, challenge)?)?;
    fork::record(&mut repo, &mut s, challenge)?;
    append(&mut repo, &mut s, Some(challenge), &events)
}
fn parent(g: &Graph<'_>) -> R<Pin> {
    let ps = g.parents()?;
    check(ps.len() == 1, "expected exactly one parent")?;
    Ok(ps[0])
}
fn replay(file: &Path, expected: &str) -> R<J> {
    let repo = Repository::open(file, Durability::Device)?;
    let head = repo.head(BRANCH)?.ok_or("missing head")?;
    check(hex(head) == expected, "untrusted head")?;
    let s = repo.load(Verify::Now)?;
    let final_graph = Graph::open(&s, head)?;
    let challenge = parent(&final_graph)?;
    let g = Graph::open(&s, challenge)?;
    let trained = parent(&g)?;
    let first = parent(&Graph::open(&s, trained)?)?;
    let foundation = Graph::open(&s, first)?;
    check(foundation.parents()?.is_empty(), "unexpected parent")?;
    let refit = train::fit(&foundation)?;
    check(
        commit(&s, &[first], &refit.0)?.pin() == trained,
        "fit mismatch",
    )?;
    let (events, mut report) = run::score(&g)?;
    check(
        commit(&s, &[challenge], &events.0)?.pin() == head,
        "history mismatch",
    )?;
    let mut traversals = 0;
    for row in final_graph.row(fixture::OUTPUT)?.uses() {
        for role in [learn_trust::Role::Execution, learn_trust::Role::Discovery] {
            learn_trust::resume(&final_graph, row.target, role, T)?;
            traversals += T;
        }
    }
    report["restored_transitions"] = json!(traversals);
    report["pins"] = json!({"foundation":hex(first),"trained":hex(trained),"challenge":hex(challenge),"head":hex(head)});
    report["fit"] = train::audit(&g)?;
    report["retained"] = fixture::check_bodies(&foundation, &final_graph)?;
    report["fork"] = fork::audit(&repo, &s, &g, &final_graph)?;
    Ok(report)
}
fn main() -> R<()> {
    let argv = std::env::args().collect::<Vec<_>>();
    let path = Path::new(
        argv.get(2)
            .ok_or("usage: learn-trust build DB | replay DB HEAD")?,
    );
    match argv[1].as_str() {
        "build" if argv.len() == 3 => println!("{}", hex(build(path)?)),
        "replay" if argv.len() == 4 => {
            println!("{}", serde_json::to_string(&replay(path, &argv[3])?)?)
        }
        _ => return Err("invalid command".into()),
    }
    Ok(())
}

#[cfg(test)]
mod tests;
