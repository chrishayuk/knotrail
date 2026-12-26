#![cfg(all(feature = "compute", feature = "sqlite"))]
use knotrail::{ordered2::*, snapshot::Error, substitution::*};
use std::collections::BTreeSet;

#[test]
fn internal_rewire_survives_rollback_without_moving_the_boundary() {
    let mut db = Repository::open(std::path::Path::new(":memory:")).unwrap();
    let edge = |id, target| EdgeDecl {
        id,
        target,
        port: 2,
        weight: 1.0,
        body: Body::new("Use", id, &[]).unwrap(),
    };
    let mut edits: Vec<_> = (1..=5)
        .map(|id| Edit::PutNode(id, Body::new("Cell", id, &[]).unwrap()))
        .collect();
    edits.extend([
        Edit::SetRow(2, vec![edge(1, 1)]),
        Edit::SetRow(3, vec![edge(2, 1)]),
        Edit::SetRow(4, vec![edge(3, 2), edge(4, 2)]),
        Edit::SetRow(5, vec![edge(5, 4), edge(6, 4)]),
    ]);
    let initial = commit(&Store::new(), &[], &edits).unwrap();
    let root = db.publish("main", &initial).unwrap();
    let selection = BTreeSet::from([2, 3, 4]);
    let read = |g: &Graph<'_>, _: &Boundary| {
        Ok(g.row(4)?
            .uses()
            .iter()
            .map(|e| (e.id, e.target))
            .collect::<Vec<_>>())
    };
    let change = Edit::ReplaceEdge(edge(4, 3));
    let result = substitute(
        &mut db,
        "main",
        root,
        &selection,
        &[change],
        read,
        |a, b| a != b,
    )
    .unwrap();
    assert!(result.published);
    assert_eq!(result.before, [(3, 2), (4, 2)]);
    assert_eq!(result.after, [(3, 2), (4, 3)]);
    assert_eq!(result.boundary.inputs.len(), 2);
    assert_eq!(
        result
            .boundary
            .outputs
            .iter()
            .map(|e| (e.edge, e.slot, e.port))
            .collect::<Vec<_>>(),
        [(5, 0, 2), (6, 1, 2)]
    );
    let back = rollback(&mut db, "main", result.candidate, root).unwrap();
    let store = db.load(Verify::Now).unwrap();
    let g = Graph::open(&store, back).unwrap();
    assert_eq!(g.state(), Graph::open(&store, root).unwrap().state());
    assert_eq!(boundary(&g, &selection).unwrap(), result.boundary);
    assert_eq!(boundary(&g, &BTreeSet::new()), Err(Error::Invalid));
    assert_eq!(boundary(&g, &BTreeSet::from([99])), Err(Error::Missing));
}
