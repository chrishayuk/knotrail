//! Regression tests at the boundaries between investigation, evidence and Core.
use knotrail::ordered2::{commit, Body, Edit, Graph, Store};
use knotrail_learn::evidence::{independence, Acquisition, Definition, Independence};
use knotrail_learn::investigation::{Index, Knowledge};
use std::collections::{BTreeMap, BTreeSet};

#[test]
fn a_reused_node_number_does_not_inherit_a_prior_audit() {
    let mut store = Store::new();
    let put = |label| Edit::PutNode(1, Body::new(label, 1, &[]).unwrap());
    let old = commit(&store, &[], &[put("Earlier")])
        .unwrap()
        .admit(&mut store)
        .unwrap();
    let new = commit(&store, &[old], &[put("Later")])
        .unwrap()
        .admit(&mut store)
        .unwrap();
    let bind = |pin| Definition::at(&Graph::open(&store, pin).unwrap(), 1).unwrap();
    let (a, b) = (bind(old), bind(new));
    assert_ne!(a, b);
    assert!(Definition::at(&Graph::open(&store, new).unwrap(), 2).is_err());
    let groups = BTreeSet::from(["witness".into()]);
    let mut history = BTreeMap::from([(
        a,
        Acquisition {
            origins: groups.clone(),
            parents: vec![],
            complete: true,
        },
    )]);
    assert_eq!(
        independence(&history, b, &groups).unwrap(),
        Independence::Unknown
    );
    // A duplicated parent cannot manufacture a second independent witness.
    // One observed overlap is decisive even with an incomplete declaration.
    history.insert(
        b,
        Acquisition {
            origins: BTreeSet::new(),
            parents: vec![a, a],
            complete: false,
        },
    );
    assert_eq!(
        independence(&history, b, &groups).unwrap(),
        Independence::Overlap(groups)
    );
}

#[test]
fn identical_outputs_leave_identity_unresolved_even_with_a_large_budget() {
    let pin = [4; 32];
    let rows = vec![vec![5, 13]; 4096];
    let idx = Index::new(pin, &rows, &[None, Some(1)]).unwrap();
    let mut run = idx.start(pin, &[(0, 5)], u64::MAX).unwrap();
    assert_eq!(run.agreement(1).unwrap(), Some(13));
    assert_eq!(run.knowledge(), Knowledge::Underdetermined);
    assert_eq!(run.distinctions().count(), 0);
    assert!(run.observe([5; 32], 1, 99).is_err());
    assert_eq!(run.remaining(), u64::MAX);
    assert_eq!(run.survivors().count(), 4096);
    assert!(Index::new(pin, &vec![vec![5]; 4097], &[Some(1)]).is_err());
    assert!(Index::new(pin, &[vec![5; 2049]], &[Some(1); 2049]).is_err());
}

#[test]
fn separating_evidence_can_be_available_but_unaffordable() {
    let pin = [6; 32];
    let idx = Index::new(pin, &[vec![1, 3], vec![1, 4]], &[None, Some(2)]).unwrap();
    let mut run = idx.start(pin, &[(0, 1)], 1).unwrap();
    assert_eq!(run.knowledge(), Knowledge::Provisional);
    assert_eq!(run.distinctions().next().unwrap().cost, 2);
    assert!(run.observe(pin, 1, 4).is_err());
    assert_eq!(run.remaining(), 1);
    assert_eq!(run.agreement(1).unwrap(), None);
    assert_eq!(run.survivors().collect::<Vec<_>>(), [0, 1]);
}
