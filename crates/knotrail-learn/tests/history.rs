use knotrail::{ordered2::*, Id, Pin};
use knotrail_learn::{
    evidence::{Independence as I, Permissions},
    history::{Decision as D, Evidence, History},
};
fn put(id: Id, label: &str) -> Edit {
    Edit::PutNode(id, Body::new(label, id, &[]).unwrap())
}
fn setup() -> (Store<'static>, Pin) {
    let mut s = Store::new();
    let p = commit(
        &s,
        &[],
        &(1..=10).map(|i| put(i, "source")).collect::<Vec<_>>(),
    )
    .unwrap()
    .admit(&mut s)
    .unwrap();
    (s, p)
}
fn add(s: &mut Store, p: Pin, id: Id, d: D) -> Pin {
    let h = History::open(s, p).unwrap();
    let c = h.append(s, id, 100 * id, &d).unwrap();
    let n = c.admit(s).unwrap();
    let r = History::open(s, n).unwrap();
    let e = r.get(id).unwrap();
    assert_eq!((e.input, e.revision, &e.decision), (p, n, &d));
    n
}
fn ev(node: Id, g: &str) -> Vec<Evidence> {
    vec![Evidence {
        node,
        group: (!g.is_empty()).then(|| g.into()),
    }]
}
fn acquire(subject: Id, parents: Vec<Id>) -> D {
    D::Acquire {
        subject,
        parents,
        evidence: ev(3, "train"),
        offers: vec![6, 7],
        reason: "first surviving candidate".into(),
        complete: true,
    }
}
fn grant(a: Id, n: Id, g: &str, k: u8) -> D {
    D::Qualify {
        acquisition: a,
        evidence: ev(n, g),
        complete: true,
        scope: "bounded".into(),
        reason: "checked".into(),
        permissions: Permissions {
            execute: k & 1 != 0,
            promote: k & 2 != 0,
        },
    }
}
#[test]
fn historical_promotion_matters() {
    let (mut s, p) = setup();
    let p = add(&mut s, p, 80, acquire(1, vec![]));
    let p = add(&mut s, p, 79, grant(80, 4, "choice", 2));
    let p = add(&mut s, p, 52, acquire(2, vec![79]));
    let p = add(&mut s, p, 53, grant(52, 5, "choice", 3));
    let p = add(&mut s, p, 54, grant(80, 8, "new", 1));
    let h = History::open(&s, p).unwrap();
    assert_eq!(
        h.independence(53).unwrap(),
        I::Overlap(["choice".to_string()].into())
    );
    assert_eq!(h.independence(79).unwrap(), I::DeclaredDisjoint);
    for id in [79, 54] {
        assert!(h.append(&s, 70, 7000, &acquire(9, vec![id])).is_err());
    }
    assert!(h.standing(52, "bounded").unwrap().execute);
    let q = add(
        &mut s,
        p,
        55,
        D::Revoke {
            target: 79,
            finding: 10,
            reason: "contaminated selection".into(),
        },
    );
    let h = History::open(&s, q).unwrap();
    assert_eq!(h.get(52).unwrap().invalidated, Some(q));
    assert_eq!(h.standing(52, "bounded"), None);
    assert!(h.standing(80, "bounded").unwrap().execute);
    assert!(
        History::open(&s, p)
            .unwrap()
            .standing(52, "bounded")
            .unwrap()
            .execute
    );
}
#[test]
fn four_states_then_no_fallback() {
    let (mut s, mut p) = setup();
    p = add(&mut s, p, 50, acquire(1, vec![]));
    for k in 0..4u8 {
        p = add(&mut s, p, 60 + k as u64, grant(50, 4, "", k));
        let h = History::open(&s, p).unwrap();
        let v = h.standing(50, "bounded").unwrap();
        assert_eq!((v.execute, v.promote), (k & 1 != 0, k & 2 != 0));
        assert_eq!(h.independence(60 + k as u64).unwrap(), I::Unknown);
        assert_eq!(h.standing(50, "new population"), None);
    }
    let q = add(
        &mut s,
        p,
        70,
        D::Revoke {
            target: 63,
            finding: 5,
            reason: "new evidence".into(),
        },
    );
    assert_eq!(History::open(&s, q).unwrap().standing(50, "bounded"), None);
    let r = add(&mut s, q, 71, grant(50, 8, "fresh", 2));
    assert!(
        History::open(&s, r)
            .unwrap()
            .standing(50, "bounded")
            .unwrap()
            .promote
    );
}
#[test]
fn revisions_invalidate_only_readers() {
    let (mut s, p) = setup();
    let p = add(&mut s, p, 50, acquire(1, vec![]));
    let p = add(&mut s, p, 51, acquire(2, vec![]));
    let p = add(&mut s, p, 52, grant(50, 4, "check", 1));
    let p = add(&mut s, p, 53, grant(51, 5, "check", 2));
    let h = History::open(&s, p).unwrap();
    assert!(h.append(&s, 54, 5400, &grant(50, 3, "fresh", 3)).is_err());
    assert!(h.append(&s, 50, 5400, &grant(50, 4, "check", 3)).is_err());
    assert!(h.append(&s, 54, 5000, &grant(50, 4, "check", 3)).is_err());
    let q = commit(&s, &[p], &[put(1, "new")])
        .unwrap()
        .admit(&mut s)
        .unwrap();
    let h = History::open(&s, q).unwrap();
    assert_eq!(h.get(50).unwrap().invalidated, Some(q));
    assert_eq!(h.standing(50, "bounded"), None);
    assert!(h.standing(51, "bounded").unwrap().promote);
    let bad = commit(&s, &[p], &[put(50, "new")])
        .unwrap()
        .admit(&mut s)
        .unwrap();
    assert!(History::open(&s, bad).is_err());
}
#[test]
fn changed_use_invalidates_even_with_equal_output_and_a_restored_row() {
    fn call(target: Id) -> Edit {
        Edit::SetRow(
            1,
            vec![EdgeDecl {
                id: 900,
                target,
                port: 0,
                weight: 1.,
                body: Body::new("invoke", 900, &[]).unwrap(),
            }],
        )
    }
    let (mut s, p) = setup();
    let p = commit(&s, &[p], &[call(8)]).unwrap().admit(&mut s).unwrap();
    let p = add(&mut s, p, 50, acquire(1, vec![]));
    let p = add(&mut s, p, 51, grant(50, 5, "check", 3));
    let q = commit(&s, &[p], &[call(9)]).unwrap().admit(&mut s).unwrap();
    let r = commit(&s, &[q], &[call(8)]).unwrap().admit(&mut s).unwrap();
    assert_eq!(
        Graph::open(&s, p).unwrap().state(),
        Graph::open(&s, r).unwrap().state()
    );
    let h = History::open(&s, r).unwrap();
    assert_eq!(h.get(51).unwrap().invalidated, Some(q));
    assert_eq!(h.standing(50, "bounded"), None);
    assert!(
        History::open(&s, p)
            .unwrap()
            .standing(50, "bounded")
            .unwrap()
            .execute
    );
}
#[test]
fn incomplete_origins_are_not_an_independence_certificate() {
    let (mut s, p) = setup();
    let mut d = acquire(1, vec![]);
    if let D::Acquire { complete, .. } = &mut d {
        *complete = false;
    }
    let p = add(&mut s, p, 50, d);
    let p = add(&mut s, p, 51, acquire(2, vec![50]));
    let p = add(&mut s, p, 52, grant(51, 5, "held", 1));
    let p = add(&mut s, p, 53, grant(51, 4, "train", 0));
    let h = History::open(&s, p).unwrap();
    assert_eq!(h.independence(52).unwrap(), I::Unknown);
    assert!(matches!(h.independence(53).unwrap(), I::Overlap(_)));
    assert!(h.append(&s, 54, 5400, &acquire(1, vec![999])).is_err());
}

use knotrail_learn::history::{Investigation, Submission};
fn member(id: Id, a: Id) -> Submission {
    Submission {
        id,
        first_edge: id * 100,
        decision: grant(a, 4, "panel", 3),
        investigation: Some(Investigation {
            family: 9,
            candidates: 2048,
            round: Some(7),
        }),
        evidence_from: Some(60),
    }
}
#[test]
fn independent_grants_can_share_evidence_without_sharing_authority() {
    let (mut s, p) = setup();
    let mut h = History::open(&s, p).unwrap();
    let p = add(&mut s, p, 50, acquire(1, vec![]));
    let p = add(&mut s, p, 51, acquire(2, vec![]));
    h.advance(&s, p).unwrap();
    let p = h
        .panel(&s, 60, 6000, &ev(4, "panel"))
        .unwrap()
        .admit(&mut s)
        .unwrap();
    h.advance(&s, p).unwrap();
    let rows = [member(61, 50), member(62, 51)];
    let q = h.append_batch(&s, &rows).unwrap().admit(&mut s).unwrap();
    h.advance(&s, q).unwrap();
    for r in &rows {
        assert_eq!(
            History::inspect(&Graph::open(&s, q).unwrap(), r.id).unwrap(),
            *r
        );
        assert_eq!(h.get(r.id).unwrap().input, p);
        assert_eq!(h.get(r.id).unwrap().investigation, r.investigation);
        assert_eq!(h.independence(r.id).unwrap(), I::DeclaredDisjoint);
    }
    let revoke = D::Revoke {
        target: 61,
        finding: 8,
        reason: "conditional".into(),
    };
    let r = add(&mut s, q, 63, revoke);
    h.advance(&s, r).unwrap();
    assert!(h.standing(50, "bounded").is_none());
    assert!(h.standing(51, "bounded").unwrap().execute);
    let t = commit(&s, &[r], &[put(4, "corrected")])
        .unwrap()
        .admit(&mut s)
        .unwrap();
    h.advance(&s, t).unwrap();
    assert!(h.standing(51, "bounded").is_none());
    assert!(h.append_batch(&s, &[member(64, 51)]).is_err());
    assert_eq!(h.get(61).unwrap().invalidated, Some(r));
    assert_eq!(h.get(62).unwrap().invalidated, Some(t));
    assert_eq!(
        h.entries().collect::<Vec<_>>(),
        History::open(&s, t).unwrap().entries().collect::<Vec<_>>()
    );
}
#[test]
fn batch_is_atomic_and_never_implies_an_order_between_dependent_decisions() {
    let (mut s, p) = setup();
    let p = add(&mut s, p, 50, acquire(1, vec![]));
    let p = add(&mut s, p, 51, acquire(2, vec![]));
    let mut h = History::open(&s, p).unwrap();
    let q = h
        .panel(&s, 60, 6000, &ev(4, "panel"))
        .unwrap()
        .admit(&mut s)
        .unwrap();
    h.advance(&s, q).unwrap();
    assert!(h.append_batch(&s, &[]).is_err());
    let a = member(61, 50);
    let b = member(62, 51);
    assert!(h.append_batch(&s, &[b.clone(), a.clone()]).is_err());
    assert!(h.append_batch(&s, &[a.clone(), member(62, 50)]).is_err());
    let mut extra = b.clone();
    extra.decision = acquire(2, vec![61]);
    extra.evidence_from = None;
    assert!(h.append_batch(&s, &[a.clone(), extra]).is_err());
    let mut extra = b.clone();
    extra.investigation.as_mut().unwrap().round = Some(0);
    assert!(h.append_batch(&s, &[extra]).is_err());
    let mut extra = b.clone();
    extra.decision = grant(51, 5, "panel", 3);
    assert!(h.append_batch(&s, &[extra]).is_err());
    let mut extra = b;
    extra.first_edge = a.first_edge;
    assert!(h.append_batch(&s, &[a, extra]).is_err());
    let rogue = commit(&s, &[q], &[put(60, "source")])
        .unwrap()
        .admit(&mut s)
        .unwrap();
    assert!(h.advance(&s, rogue).is_err());
    assert_eq!(h.head(), q);
    assert!(h.advance(&s, p).is_err());
    assert_eq!(h.head(), q);
}
#[test]
fn projected_history_keeps_a_superseded_selection_across_native_compaction() {
    let (mut s, p) = setup();
    let p = add(&mut s, p, 50, acquire(1, vec![]));
    let p = add(&mut s, p, 51, grant(50, 4, "selection", 2));
    let p = add(&mut s, p, 52, acquire(2, vec![51]));
    let p = add(&mut s, p, 53, grant(52, 5, "selection", 1));
    let old = add(&mut s, p, 54, grant(50, 6, "discardable", 3));
    let p = add(&mut s, old, 55, grant(50, 7, "replacement", 1));
    let packed = compact(&s, &[p], 128).unwrap();
    drop(s);
    let mut s = Store::new();
    s.attach(packed.bytes(), packed.pin(), Verify::Now).unwrap();
    let h = History::open(&s, p).unwrap();
    let v = h.current();
    drop(h);
    assert_eq!(v.head(), p);
    assert_eq!(
        v.entries().map(|e| e.id).collect::<Vec<_>>(),
        vec![50, 51, 52, 53, 55]
    );
    assert!(matches!(v.independence(53).unwrap(), I::Overlap(_)));
    assert!(!v.standing(50, "bounded").unwrap().promote);
    assert_eq!(
        History::inspect(&Graph::open(&s, old).unwrap(), 54)
            .unwrap()
            .decision,
        grant(50, 6, "discardable", 3)
    );
}
