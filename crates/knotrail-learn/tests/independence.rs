use knotrail_learn::{evidence::*, investigation::*};
use std::collections::{BTreeMap, BTreeSet};
fn key(x: u8) -> Definition {
    Definition {
        revision: [x; 32],
        node: 1,
    }
}
fn origins(x: &str) -> BTreeSet<String> {
    BTreeSet::from([x.into()])
}
fn origin(x: &str, ps: &[u8]) -> Acquisition {
    Acquisition {
        origins: origins(x),
        parents: ps.iter().copied().map(key).collect(),
        complete: true,
    }
}
#[test]
fn ancestors_and_siblings() {
    let mut h = BTreeMap::from([
        (key(3), origin("deploy", &[2, 1])),
        (key(2), origin("selected", &[1])),
        (key(1), origin("teacher", &[])),
    ]);
    let judge = |h: &BTreeMap<_, _>, id| independence(h, key(id), &origins("test")).unwrap();
    assert_eq!(judge(&h, 3), Independence::DeclaredDisjoint);
    h.get_mut(&key(3)).unwrap().parents = vec![key(2)];
    h.get_mut(&key(1)).unwrap().origins = origins("test");
    assert_eq!(judge(&h, 3), Independence::Overlap(origins("test")));
    h.remove(&key(1));
    assert_eq!(judge(&h, 3), Independence::Unknown);
    h.insert(key(1), origin("fold", &[3]));
    assert!(independence(&h, key(3), &origins("test")).is_err());
    h.insert(key(1), origin("fold", &[]));
    h.get_mut(&key(1)).unwrap().complete = false;
    assert_eq!(judge(&h, 3), Independence::Unknown);
    assert_eq!(
        independence(&h, key(3), &BTreeSet::new()).unwrap(),
        Independence::Unknown
    );
}
fn contract(execute: bool, promote: bool) -> Contract {
    Contract {
        subject: key(1),
        incumbent: "a".into(),
        objective: "terminal".into(),
        continuation: "closed-loop/3".into(),
        population: "fixtures".into(),
        permissions: Permissions { execute, promote },
    }
}
#[test]
fn distinct_denominators_and_permissions() {
    let rows = vec![
        Consequence {
            event: "a".into(),
            group: "1".into(),
            granted: true,
            invoked: false,
            changed: None,
            immediate: None,
            subsequent: Some(0.),
        },
        Consequence {
            event: "b".into(),
            group: "1".into(),
            granted: true,
            invoked: true,
            changed: Some(false),
            immediate: Some(0.),
            subsequent: Some(-1.),
        },
        Consequence {
            event: "c".into(),
            group: "2".into(),
            granted: true,
            invoked: true,
            changed: Some(true),
            immediate: Some(1.),
            subsequent: None,
        },
    ];
    let ids = rows.iter().map(|r| r.event.clone()).collect::<Vec<_>>();
    for promote in [false, true] {
        let r = assess(contract(true, promote), &BTreeMap::new(), &ids, &rows).unwrap();
        assert_eq!(
            (r.granted, r.invoked, r.changed, r.unknown_change),
            (3, 2, 1, 1)
        );
        assert_eq!(
            (r.immediate.gains, r.subsequent.losses, r.subsequent.missing),
            (1, 1, 1)
        );
        assert_eq!(r.independence, Independence::Unknown);
        assert!(assess(contract(false, promote), &BTreeMap::new(), &ids, &rows).is_err());
    }
    let reject = |r: &[Consequence]| {
        assert!(assess(contract(true, false), &BTreeMap::new(), &ids, r).is_err())
    };
    let mut x = rows.clone();
    x[1].granted = false;
    reject(&x);
    let mut x = rows.clone();
    x[1].immediate = Some(f64::NAN);
    reject(&x);
    let mut x = rows.clone();
    x.swap(0, 2);
    reject(&x);
    reject(&rows[..1]);
}
#[test]
fn support_and_permission() {
    let pin = [1; 32];
    let table = [vec![4, 0, 5], vec![4, 0, 6]];
    let panel = Index::new(pin, &table, &[None, None, Some(2)]).unwrap();
    let mut r = panel.start(pin, &[(0, 4), (1, 0)], 2).unwrap();
    assert_eq!(r.knowledge(), Knowledge::Provisional);
    assert_eq!(r.agreement(0).unwrap(), Some(4));
    assert_eq!(r.agreement(2).unwrap(), None);
    assert_eq!(
        r.distinctions().collect::<Vec<_>>(),
        [Distinction {
            probe: 2,
            cost: 2,
            pairs: 1
        }]
    );
    assert!(r.observe(pin, 0, 4).is_err());
    assert!(r.observe([2; 32], 2, 5).is_err());
    assert_eq!(r.remaining(), 2);
    r.observe(pin, 2, 5).unwrap();
    assert_eq!(r.knowledge(), Knowledge::Established);
    assert!(r.observe(pin, 2, 6).is_err());
    assert_eq!(r.agreement(2).unwrap(), Some(5));
    let mut challenged = panel.start(pin, &[(2, 5)], 2).unwrap();
    challenged.observe(pin, 2, 6).unwrap();
    assert_eq!(challenged.knowledge(), Knowledge::Contradicted);
    assert_eq!(challenged.agreement(0).unwrap(), None);
    let hidden = Index::new(pin, &table, &[Some(1), None, None]).unwrap();
    assert_eq!(
        hidden.start(pin, &[(0, 4)], 20).unwrap().knowledge(),
        Knowledge::Underdetermined
    );
    assert_eq!(
        panel.start(pin, &[(0, 4)], 0).unwrap().knowledge(),
        Knowledge::Provisional
    );
}
#[test]
fn indexed_matches_literal_pairs() {
    for n in [1, 2, 63, 64, 65, 128, 164, 512] {
        let table = (0..n)
            .map(|h| {
                (0..8)
                    .map(|j| (h >> (j % 4)) % (j + 1))
                    .collect::<Vec<i64>>()
            })
            .collect::<Vec<_>>();
        let pin = [1; 32];
        let idx = Index::new(pin, &table, &[Some(1); 8]).unwrap();
        for evidence in [vec![], vec![(2, 1)], vec![(3, 7)]] {
            let r = idx.start(pin, &evidence, 8).unwrap();
            let ids = (0..table.len())
                .filter(|&i| evidence.iter().all(|&(q, y)| table[i][q] == y))
                .collect::<Vec<_>>();
            assert_eq!(r.survivors().collect::<Vec<_>>(), ids);
            let expected = (0..8)
                .filter_map(|probe| {
                    let mut pairs = 0;
                    for (i, &a) in ids.iter().enumerate() {
                        for &b in &ids[..i] {
                            pairs += u64::from(table[a][probe] != table[b][probe]);
                        }
                    }
                    (pairs > 0).then_some(Distinction {
                        probe,
                        cost: 1,
                        pairs,
                    })
                })
                .collect::<Vec<_>>();
            assert_eq!(r.distinctions().collect::<Vec<_>>(), expected);
        }
    }
}
