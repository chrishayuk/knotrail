use super::*;
use learn_trust::{advance, decide, resume, start, Action, Observation, Role};

fn study() -> R<(Store<'static>, Pin, Pin)> {
    let mut s = Store::new();
    let root = commit(&s, &[], &fixture::foundation()?.0)?.admit(&mut s)?;
    let plans = train::fit(&Graph::open(&s, root)?)?;
    let learned = commit(&s, &[root], &plans.0)?.admit(&mut s)?;
    let exam = commit(&s, &[learned], &fixture::challenge()?.0)?.admit(&mut s)?;
    Ok((s, root, exam))
}
#[test]
fn stale_pins_wrong_requests_and_unsupported_observations_fail() -> R<()> {
    let (s, root, p) = study()?;
    let g = Graph::open(&s, p)?;
    let c = start(&g, 5005, Role::Execution, 7000)?;
    assert!(decide(&g, &c, 8001).is_err());
    let d = decide(&g, &c, 8000)?;
    assert_eq!(d.action(), Action::Use);
    assert!(advance(&g, &d, Observation::Idle).is_err());
    assert!(advance(&Graph::open(&s, root)?, &d, Observation::Success).is_err());
    let decline = decide(&g, &start(&g, 5000, Role::Execution, 7000)?, 8000)?;
    assert!(advance(&g, &decline, Observation::Success).is_err());
    Ok(())
}

#[test]
fn distinguish_missing_from_contrary_even_at_same_decision() -> R<()> {
    let (s, _, p) = study()?;
    let g = Graph::open(&s, p)?;
    let d = decide(&g, &start(&g, 5005, Role::Execution, 7000)?, 8000)?;
    let bad = advance(&g, &d, Observation::Failure)?;
    let absent = advance(&g, &d, Observation::Missing)?;
    assert_ne!(bad.gate(), absent.gate());
    for (c, bits, age) in [(&bad, 2, 0), (&absent, 3, 1)] {
        let state = g.get(edge(&g, c.gate(), 6, "State")?)?.record;
        assert_eq!((prop(state, "bits")?, prop(state, "age")?), (bits, age));
    }
    Ok(())
}

#[test]
fn authority_is_independent_and_cannot_be_overridden_by_confidence() -> R<()> {
    let (s, _, p) = study()?;
    let g = Graph::open(&s, p)?;
    for (role, bit) in [(Role::Execution, 1), (Role::Discovery, 2)] {
        let mut c = start(&g, 5001, role, 7012)?;
        for (i, mask) in [3, 1, 2, 0].iter().enumerate() {
            let q = edge(&g, 7012, i + 1, "Request")?;
            let d = decide(&g, &c, q)?;
            let enabled = mask & bit != 0;
            assert_eq!(d.action() == Action::Use, enabled);
            c = advance(
                &g,
                &d,
                if enabled {
                    Observation::Success
                } else {
                    Observation::Idle
                },
            )?;
        }
    }
    Ok(())
}

#[test]
fn learned_graph_edits_are_authoritative() -> R<()> {
    let (mut s, _, p) = study()?;
    let g = Graph::open(&s, p)?;
    let c = start(&g, 5005, Role::Execution, 7000)?;
    assert_eq!(decide(&g, &c, 8000)?.action(), Action::Use);
    let mut w = Write::default();
    w.node(
        c.gate(),
        "Gate",
        &[("role", 0), ("accept", 0), ("audit_limit", -1)],
        &[],
    )?;
    let changed = commit(&s, &[p], &w.0)?.admit(&mut s)?;
    let other = Graph::open(&s, changed)?;
    assert!(decide(&other, &c, 8000).is_err());
    let d = decide(&other, &start(&other, 5005, Role::Execution, 7000)?, 8000)?;
    assert_eq!(d.action(), Action::Decline);
    assert_eq!(
        decide(&Graph::open(&s, p)?, &c, 8000)?.action(),
        Action::Use
    );
    Ok(())
}

#[test]
fn same_example_fit_can_fail_later() -> R<()> {
    let (s, _, p) = study()?;
    let g = Graph::open(&s, p)?;
    let a = fixture::assess(&g, 30, 8006, 1)?;
    let b = fixture::assess(&g, 30, 8042, 1)?;
    assert_eq!((a.candidate, a.output), (b.candidate, b.output));
    assert_eq!((a.matching, b.matching), (3, 2));
    assert!(a.success && !b.success);
    Ok(())
}

#[test]
fn replay_restore_and_reject_changed_charge() -> R<()> {
    let (mut s, root, p) = study()?;
    let (data, report) = run::score(&Graph::open(&s, p)?)?;
    let head = commit(&s, &[p], &data.0)?.admit(&mut s)?;
    let g = Graph::open(&s, head)?;
    fixture::check_bodies(&Graph::open(&s, root)?, &g)?;
    let history = 12242;
    let c = resume(&g, history, Role::Execution, 12)?;
    let decision = decide(&g, &c, 8048)?;
    assert_eq!(decision.action(), Action::Audit);
    assert_eq!(decision.charged(), 1);
    let after = advance(&g, &decision, Observation::Success)?;
    assert_eq!(
        after.gate(),
        resume(&g, history, Role::Execution, 13)?.gate()
    );
    assert!(resume(&g, history, Role::Execution, 19).is_err());
    assert_eq!(
        report["policies"]["Probe"]["reversal_delays"],
        json!([[1, 1], [1, 1]])
    );
    assert_eq!(
        report["policies"]["Learn"]["reversal_delays"],
        json!([[1, 1], [null, null]])
    );
    let tick = edge(&g, history, 14, "Decision")?;
    let mut w = Write::default();
    w.node(
        tick,
        "Turn",
        &[("execute", 2), ("direct_fee", 99), ("execution_sign", 3)],
        &[],
    )?;
    let mutated = commit(&s, &[head], &w.0)?.admit(&mut s)?;
    assert!(resume(&Graph::open(&s, mutated)?, history, Role::Execution, 13).is_err());
    Ok(())
}
