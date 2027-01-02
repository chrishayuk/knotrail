use learn_credit::{compare, decompose, digest, Arm, Contrast, Plan, Receipt};
use Arm::*;

fn plan() -> Plan {
    Plan {
        protocol: "test/1".into(),
        producer: "fixture".into(),
        consumer: "policy".into(),
        use_id: "definition-1/second-use".into(),
        origin_pin: digest(b"revision"),
        evidence_pin: digest(b"ordered inputs"),
        budget: "matched".into(),
        seed: Some(7),
        unit: "points".into(),
        assumptions: "paired roots".into(),
        cases: vec!["a".into(), "b".into(), "c".into(), "d".into()],
        interventions: [
            Enabled,
            Base,
            Withheld,
            Once,
            Repeat,
            Denied,
            Offered,
            Reference,
            Alternative,
        ]
        .into_iter()
        .map(|arm| (arm, digest(format!("{arm:?}").as_bytes())))
        .collect(),
    }
}
fn arm(p: &Plan, a: Arm, data: [Option<f64>; 4]) -> Receipt {
    Receipt::capture(p, a, p.cases.iter().cloned().zip(data).collect()).unwrap()
}
fn complete(p: &Plan, a: Arm, v: [f64; 4]) -> Receipt {
    arm(p, a, v.map(Some))
}

#[test]
fn common_support_prevents_population_mixing() {
    let p = plan();
    let e = arm(&p, Enabled, [Some(9.), Some(100.), Some(2.), None]);
    let b = arm(&p, Base, [Some(3.), None, Some(7.), Some(6.)]);
    let w = arm(&p, Withheld, [Some(4.), Some(1.), Some(5.), None]);
    let m = decompose(&p, &e, &b, &w).unwrap();
    assert_eq!(m.observed["EBW"], 2);
    assert_eq!(m.observed["E-W"], 1);
    assert_eq!(m.observed["-B-"], 1);
    assert_eq!(m.endpoint_pairs.effect, Some(101.));
    assert_eq!(m.information.effect, Some(1.));
    assert_eq!(m.allocation.effect, Some(1.));
    assert_eq!(m.total.effect, Some(2.));
    assert_eq!(m.total.excluded, 2);
    assert_eq!(m.total.coverage.gross_gain, 5.);
    assert_eq!(m.total.coverage.gross_loss, 3.);
    assert_eq!(m.closure_residual, Some(0.));
}

#[test]
fn absence_is_not_a_zero_effect() {
    let p = plan();
    let none = arm(&p, Base, [None; 4]);
    let e = complete(&p, Enabled, [4.; 4]);
    let w = complete(&p, Withheld, [4.; 4]);
    let a = decompose(&p, &e, &none, &w).unwrap();
    assert_eq!(a.endpoint_pairs.effect, Some(0.));
    assert_eq!(a.total.effect, None);
    assert_eq!(a.information.paired_totals, None);
    assert_eq!(a.closure_residual, None);
    let info = compare(&p, Contrast::Information, &none, &e).unwrap();
    assert_eq!(info.effect, None);
    assert_eq!(info.coverage.gained_coverage, 4);
}

#[test]
fn conservation_is_not_unique_attribution() {
    let p = plan();
    let e = complete(&p, Enabled, [2.; 4]);
    let w = complete(&p, Withheld, [1.; 4]);
    for mid in [-10., 1., 2., 7.] {
        let mut control = p.clone();
        control
            .interventions
            .insert(Base, digest(format!("other baseline {mid}").as_bytes()));
        let rep = |r: &Receipt| Receipt::capture(&control, r.arm, r.rows.clone()).unwrap();
        let m = decompose(
            &control,
            &rep(&e),
            &complete(&control, Base, [mid; 4]),
            &rep(&w),
        )
        .unwrap();
        assert_eq!(m.total.effect, Some(4.));
        assert_eq!(m.information.effect, Some(4. * (2. - mid)));
        assert_eq!(m.allocation.effect, Some(4. * (mid - 1.)));
    }
}

#[test]
fn changes_and_reordering_fail_closed() {
    let p = plan();
    let x = complete(&p, Once, [0.; 4]);
    let y = complete(&p, Repeat, [1.; 4]);
    assert!(compare(&p, Contrast::Continuation, &y, &x).is_err());
    assert!(compare(&p, Contrast::Acquisition, &x, &y).is_err());
    for change in 0..5 {
        let mut other = y.clone();
        match change {
            0 => other.intervention_pin = digest(b"new programme"),
            1 => other.rows[0].1 = Some(2.),
            2 => other.rows.swap(0, 2),
            3 => other.rows[0].0 = other.rows[2].0.clone(),
            _ => other.rows[2].1 = Some(f64::NAN),
        }
        assert!(compare(&p, Contrast::Continuation, &x, &other).is_err());
    }
    let mut changed = p.clone();
    changed.consumer = "new consumer".into();
    let revised = complete(&changed, Repeat, [1.; 4]);
    assert!(compare(&p, Contrast::Continuation, &x, &revised).is_err());
    changed.origin_pin = "stale".into();
    assert!(changed.pin().is_err());
    changed = p.clone();
    changed.cases[1] = "a".into();
    assert!(changed.pin().is_err());
}

#[test]
fn directional_coverage_and_overflow() {
    let p = plan();
    let a = arm(&p, Reference, [Some(0.), None, Some(1.), None]);
    let b = arm(&p, Alternative, [None, None, Some(4.), Some(0.)]);
    let m = compare(&p, Contrast::Computational, &a, &b).unwrap();
    assert_eq!(m.paired_totals, Some([1., 4.]));
    assert_eq!(
        (
            m.coverage.gained_coverage,
            m.coverage.lost_coverage,
            m.coverage.both_absent
        ),
        (1, 1, 1)
    );
    let big = complete(&p, Reference, [f64::MAX; 4]);
    let other = complete(&p, Alternative, [f64::MAX; 4]);
    assert!(compare(&p, Contrast::Computational, &big, &other).is_err());
}

#[test]
fn root_outcomes_can_offset() {
    let p = plan();
    let a = complete(&p, Once, [0., 1., 2., 3.]);
    let b = complete(&p, Repeat, [1., 0., 2., 3.]);
    let m = compare(&p, Contrast::Continuation, &a, &b).unwrap();
    assert_eq!(m.effect, Some(0.));
    assert_eq!(
        (m.coverage.improved, m.coverage.degraded, m.coverage.equal),
        (1, 1, 2)
    );
    assert_eq!(m.deltas[1], ("b".into(), Some(-1.)));
}
