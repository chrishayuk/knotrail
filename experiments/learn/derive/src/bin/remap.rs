//! One bounded second-order edit on a disposable INVENT-009 teacher.
//! Each cold bind goes through the original transform executable.
use knotrail::{ordered2::*, Id, Pin};
use serde_json::{json, Value as J};
use std::{
    io::Write,
    path::Path,
    process::{Command, Stdio},
};
type R<T> = Result<T, Box<dyn std::error::Error>>;
fn hex(p: Pin) -> String {
    p.iter().map(|x| format!("{x:02x}")).collect()
}
fn main() -> R<()> {
    let path = std::env::args().nth(1).ok_or("remap DB")?;
    let mut db = Repository::open(Path::new(&path), Durability::Device)?;
    let mut store = db.load(Verify::Now)?;
    let before = db.head("transform")?.ok_or("trainer")?;
    let g = Graph::open(&store, before)?;
    let refs = |id: Id| -> R<Vec<Id>> { Ok(g.row(id)?.uses().iter().map(|a| a.target).collect()) };
    let code = |ids: &[Id]| -> R<Vec<Id>> {
        ids.iter()
            .map(|&n| match g.get(n)?.record.get("argument") {
                Some(Value::Uint(x)) => Ok(x),
                _ => Err("not a slot".into()),
            })
            .collect()
    };
    let mut edits = vec![];
    let mut audit = vec![];
    for node in g.nodes()? {
        if node.record.label != "derivation" {
            continue;
        }
        let child = node.id - 4;
        let parents = refs(node.id)?;
        let [a, b] = parents[..] else {
            return Err("two parents required".into());
        };
        let left = refs(a)?;
        let cmd = json!({"op":"bind","pin":hex(before),"sources":left,"program":b});
        let mut job = Command::new(std::env::current_exe()?.with_file_name("transform"))
            .arg(&path)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()?;
        writeln!(job.stdin.take().ok_or("pipe")?, "{cmd}")?;
        let response = job.wait_with_output()?;
        if !response.status.success() {
            return Err("bind process".into());
        }
        let report: J = serde_json::from_slice(&response.stdout)?;
        let next: Vec<Id> = serde_json::from_value(report["references"].clone())?;
        let old = refs(child)?;
        let mut sorted = next.clone();
        sorted.sort_unstable();
        let mut original = left.clone();
        original.sort_unstable();
        if next.len() != 3
            || sorted != original
            || old == next
            || next == left
            || code(&old)? != code(&next)?
        {
            return Err("incompatible rebind".into());
        }
        for (edge, target) in g.row(child)?.uses().iter().zip(&next) {
            edits.push(Edit::ReplaceEdge(EdgeDecl {
                id: edge.id,
                port: 0,
                weight: 1.,
                target: *target,
                body: Body::new("connect", edge.id, &[])?,
            }));
        }
        audit.push(
            json!({"program":child,"before":old,"first":a,"slots":left,"operator":b,"after":next}),
        );
    }
    if audit.len() != 2 {
        return Err("expected two composites".into());
    }
    let c = commit(&store, &[before], &edits)?;
    let next = c.clone().admit(&mut store)?;
    db.branch_at("rebound", before, &store)?;
    db.publish("rebound", &c, &[])?;
    println!(
        "{}",
        json!({"before":hex(before),"after":hex(next),"edits":audit})
    );
    Ok(())
}
