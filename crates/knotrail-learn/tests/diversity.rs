use knotrail_learn::diversity::{compare, Authority, Catalogue, Overlap};
use knotrail_learn::evidence::Definition;

fn id(node: u64) -> Definition {
    Definition {
        revision: [1; 32],
        node,
    }
}

fn arm(left: bool, right: bool, signatures: usize) -> Catalogue {
    let grant = |allowed: bool, execute| Authority {
        execute,
        promotion: allowed.then_some(5),
    };
    Catalogue {
        root: id(3),
        population: "held-v1".into(),
        protocol: "ordered-v1".into(),
        unit: "trials".into(),
        definitions: [
            (id(1), grant(left, Some(false))),
            (id(2), grant(right, Some(true))),
        ]
        .into(),
        signatures,
        matches: vec![
            ("a".into(), Some(left)),
            ("b".into(), Some(right)),
            ("c".into(), Some(true)),
        ],
    }
}

#[test]
fn withheld_and_non_executing_are_independent() {
    let (a, b, all) = (arm(true, false, 4), arm(false, true, 3), arm(true, true, 5));
    let m = compare(&a, &b, Some(&all)).unwrap();
    assert_eq!(
        m.overlap,
        Some(Overlap {
            budget: 10,
            left_only: 2,
            shared: 2,
            right_only: 1
        })
    );
    assert_eq!(
        (m.common_matches, m.tasks.improved, m.tasks.degraded),
        (1, 1, 1)
    );
    let wider = compare(&a, &all, None).unwrap();
    assert_eq!(wider.budgets, [5, 10]);
    assert!(wider.overlap.is_none());
}

#[test]
fn a_missing_match_is_neither_a_loss_nor_a_measurement_of_overlap() {
    let (a, mut b, all) = (arm(true, false, 4), arm(false, true, 3), arm(true, true, 5));
    b.matches[0].1 = None;
    let m = compare(&a, &b, None).unwrap();
    assert_eq!((m.tasks.lost_coverage, m.tasks.degraded), (1, 0));
    assert!(compare(&a, &b, Some(&all)).is_err());
    b.matches.reverse();
    assert!(compare(&a, &b, None).is_err());
}

#[test]
fn union_requires_same_revision_protocol_grants_and_exact_coverage() {
    let (a, b) = (arm(true, false, 4), arm(false, true, 3));
    let reject = |mutate: fn(&mut Catalogue)| {
        let mut all = arm(true, true, 5);
        mutate(&mut all);
        assert!(compare(&a, &b, Some(&all)).is_err());
    };
    reject(|c| c.population.push('2'));
    reject(|c| c.root.revision = [2; 32]);
    reject(|c| c.protocol.push('2'));
    reject(|c| c.unit.clear());
    reject(|c| c.signatures = 8);
    reject(|c| c.signatures = 3);
    reject(|c| c.matches[1].1 = Some(false));
    reject(|c| c.definitions.get_mut(&id(2)).unwrap().promotion = Some(4));
    reject(|c| c.definitions.get_mut(&id(1)).unwrap().execute = Some(true));
    reject(|c| c.definitions.get_mut(&id(2)).unwrap().promotion = Some(u64::MAX));
    assert!(compare(&a, &a, Some(&a)).is_err());
}
