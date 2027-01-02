//! Disposable first-import conformance.
use knotrail::{ordered2::*, Error};
use learn_invent_control::*;
use std::path::Path;
fn main() -> R<()> {
    let args: Vec<_> = std::env::args().collect();
    let path = Path::new(&args[2]);
    let op = &args[1];
    let s = Store::new();
    let a = attrs(1, "A", &[])?;
    let b = attrs(2, "B", &[])?;
    let link = row(1, &[(2, "Left"), (2, "Right")])?;
    let edits = vec![a.clone(), link.clone(), b.clone()];
    let pin = commit(&s, &[], &edits)?.pin();
    if op == "empty" || op == "full" {
        let repo = Repository::open(path, Durability::Device)?;
        assert_eq!(repo.head("one")?, (op == "full").then_some(pin));
        let cold = repo.load(Verify::Now)?;
        if op == "full" {
            let g = Graph::open(&cold, pin)?;
            let r = g.row(1)?;
            let u = r.uses();
            assert_eq!(u.len(), 2);
            assert_ne!(u[0].id, u[1].id);
            assert_eq!(u[0].target, u[1].target);
        }
        return Ok(());
    }
    let mut repo = if op == "mid" {
        Repository::create(path, Durability::Device)?
    } else {
        Repository::open(path, Durability::Device)?
    };
    let invalid = [
        vec![a.clone(), a.clone()],
        vec![b.clone(), a.clone()],
        vec![a.clone(), link.clone()],
        vec![a.clone(), link.clone(), link.clone(), b.clone()],
        vec![a.clone(), row(2, &[])?, b.clone()],
        vec![a.clone(), Edit::RemoveNode(1)],
    ];
    for batch in invalid {
        assert!(ordered_import(&s, batch.len(), batch.into_iter().map(Ok)).is_err())
    }
    assert!(ordered_import(&s, 4, edits.clone().into_iter().map(Ok)).is_err());
    assert!(ordered_import(&s, 2, [Ok(a), Err(Error::Invalid)].into_iter()).is_err());
    let c = ordered_import(
        &s,
        3,
        edits.into_iter().enumerate().map(|(i, e)| {
            if op == "mid" && i == 2 {
                std::process::exit(71)
            }
            Ok(e)
        }),
    )?;
    assert_eq!(c.pin(), pin);
    if op == "staged" {
        std::process::exit(72)
    }
    repo.publish("one", &c, &[])?;
    std::process::exit(73)
}
