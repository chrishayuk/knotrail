//! Independent, read-only consumer. Gets no labels or domain scoring code.
use knotrail::ordered2::{Durability, Graph, Repository, Verify};
use learn_trust::{decide, resume, Result, Role};
fn main() -> Result<()> {
    let args = std::env::args().collect::<Vec<_>>();
    if args.len() != 5 {
        return Err("expected DB HEAD HISTORY COMPLETED".into());
    }
    let repo = Repository::open(std::path::Path::new(&args[1]), Durability::Device)?;
    let head = repo.head("trust")?.ok_or("missing branch")?;
    let actual: String = head.iter().map(|x| format!("{x:02x}")).collect();
    if actual != args[2] {
        return Err("stale head".into());
    }
    let store = repo.load(Verify::Now)?;
    let g = Graph::open(&store, head)?;
    let history = args[3].parse()?;
    let n = args[4].parse()?;
    for role in [Role::Execution, Role::Discovery] {
        let c = resume(&g, history, role, n)?;
        let stream = g.row(history)?.uses()[1].target;
        let request = g
            .row(stream)?
            .uses()
            .get(n + 1)
            .ok_or("no more requests")?
            .target;
        let d = decide(&g, &c, request)?;
        println!(
            "{role:?} request {request} gate {} action {:?} charge {}",
            d.gate(),
            d.action(),
            d.charged()
        );
    }
    Ok(())
}
