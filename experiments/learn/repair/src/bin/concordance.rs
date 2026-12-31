//! Inspect the previous immutable study through public Core records.
use knotrail::{ordered2::*, Id};
use learn_invent_control::*;
use serde_json::json;
use std::path::Path;
fn main() -> R<()> {
    let arg = std::env::args().nth(1).ok_or("database")?;
    let repo = Repository::open(Path::new(&arg), Durability::Device)?;
    let store = repo.load(Verify::Now)?;
    let h = repo.head("justify/lab")?.ok_or("study")?;
    let g = Graph::open(&store, h)?;
    let mut rows = vec![];
    for edge in g.row(4)?.uses().iter().filter(|e| e.record.label == "Try") {
        let id = edge.target;
        let root = link(&g, id, "Condition")?;
        let pair = g.row(root)?.uses()[0].target;
        let mut nodes = vec![];
        let mut visit = |k: Id| -> R<()> {
            let r = g.get(k)?.record;
            let edges = g
                .row(k)?
                .uses()
                .iter()
                .map(|e| json!([e.record.label, e.target]))
                .collect::<Vec<_>>();
            if r.label == "Occupancy" {
                nodes.push(json!({"id":k,"type":r.label,"xyz":[int(r,"dx")?,int(r,"dy")?,int(r,"owner")?]}));
            } else {
                nodes.push(json!({"id":k,"type":r.label,"edges":edges}));
            }
            Ok(())
        };
        for k in [id, root, pair] {
            visit(k)?;
        }
        for target in g.row(pair)?.uses() {
            visit(target.target)?;
        }
        for target in &g.row(root)?.uses()[1..] {
            visit(target.target)?;
        }
        for target in g
            .row(id)?
            .uses()
            .iter()
            .filter(|e| e.record.label == "Ablation")
        {
            visit(target.target)?;
        }
        rows.push(json!({"id":id,"clause":root,"pair":pair,"nodes":nodes}));
    }
    println!("{}", json!({"head":hex(h),"rows":rows}));
    Ok(())
}
