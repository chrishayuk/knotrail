use knotrail::ordered2::{load, Body, Store};
use knotrail_learn::{qualify, qualify_scores, replay, Plan};

#[test]
fn reopening_uses_the_exact_core_commit() {
    let mut store = Store::new();
    let commit = load(
        &store,
        [7; 32],
        [Ok((17, Body::new("Predicate", 17, &[]).unwrap(), vec![]))],
    )
    .unwrap();
    let id: String = commit.pin().iter().map(|v| format!("{v:02x}")).collect();
    commit.admit(&mut store).unwrap();
    let graph = replay::reopen(&store, &id).unwrap();
    assert_eq!(graph.get(17).unwrap().record.label, "Predicate");
    for wrong in [
        "main".to_string(),
        id.to_uppercase(),
        "00".repeat(32),
        "é".repeat(32),
    ] {
        assert!(replay::reopen(&store, &wrong).is_err());
    }
}

#[test]
fn discovery_opportunities_are_inspectable() {
    for (raw, rows) in [
        (include_str!("fixtures/zero.json"), vec![2381; 3]),
        (include_str!("fixtures/organise.json"), vec![15]),
    ] {
        let p: Plan = serde_json::from_str(raw).unwrap();
        assert_eq!(p.lessons.len(), rows.len());
        for (lesson, n) in p.lessons.iter().zip(rows) {
            assert!(lesson.offers(&p.target));
            assert_eq!(lesson.evidence["rows"], n);
            assert!(!lesson.offers("unlisted"));
        }
    }
}

#[test]
fn adverse_majority_can_have_positive_net_benefit() {
    let base = [
        ("a".into(), Some(0.)),
        ("b".into(), Some(0.)),
        ("c".into(), Some(0.)),
    ];
    let mut test = [
        ("a".into(), Some(-1.)),
        ("b".into(), Some(-2.)),
        ("c".into(), Some(3.5)),
    ];
    let m = qualify_scores(&base, &test).unwrap();
    assert_eq!((m.degraded, m.improved, m.net), (2, 1, 0.5));
    assert_eq!((m.gross_gain, m.gross_loss), (3.5, 3.0));
    test.reverse();
    assert!(qualify_scores(&base, &test).is_err());
    for bad in [f64::INFINITY, f64::NAN] {
        assert!(qualify_scores(&[("x".into(), None)], &[("x".into(), Some(bad))]).is_err());
    }
    assert!(qualify_scores(
        &[("x".into(), Some(-f64::MAX))],
        &[("x".into(), Some(f64::MAX))]
    )
    .is_err());
}

#[test]
fn coverage_and_integer_extremes() {
    let m = qualify(
        &[
            ("x".into(), Some(i64::MIN)),
            ("y".into(), None),
            ("z".into(), None),
        ],
        &[
            ("x".into(), Some(i64::MAX)),
            ("y".into(), Some(0)),
            ("z".into(), None),
        ],
    )
    .unwrap();
    assert_eq!(m.net, i128::from(u64::MAX));
    assert_eq!(
        (m.both_absent, m.gained_coverage, m.scored_pairs),
        (1, 1, 1)
    );
    assert!(qualify(&[], &[]).is_err());
}

// Archived LEARN-008, evidence/v09/reuse/final/new.tsv, clean, seed=1,
// m=16. Score is negative evaluations until discovery. A capped failure
// has no observed time to discovery and must be accounted for separately.
#[test]
fn inherited_regions_can_lower_cost_and_still_cause_regressions() {
    type Cases = Vec<(String, Option<i64>)>;
    let cases: std::collections::BTreeMap<String, Cases> =
        serde_json::from_str(include_str!("fixtures/reuse.json")).unwrap();
    let m = qualify(&cases["empty"], &cases["experienced"]).unwrap();
    assert_eq!(
        (m.scored_pairs, m.gained_coverage, m.lost_coverage),
        (8, 4, 0)
    );
    assert_eq!(
        (m.improved, m.degraded, m.gross_gain, m.gross_loss),
        (6, 2, 106557, 3075)
    );
    let irrelevant = qualify(&cases["empty"], &cases["irrelevant"]).unwrap();
    assert_eq!(
        (
            irrelevant.lost_coverage,
            irrelevant.both_absent,
            irrelevant.gross_loss
        ),
        (1, 4, 4571540)
    );
}
