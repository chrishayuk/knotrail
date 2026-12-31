use super::*;
use fixture::*;

fn gate(policy: Id, role: usize, state: Id) -> Id {
    2000 + (policy - 300) * 32 + role as Id * 12 + state - 200
}
fn parameter(role: usize, state: Id) -> Id {
    1000 + role as Id * 12 + state - 200
}
pub fn reward(g: &Graph<'_>, role: usize, good: bool) -> R<i64> {
    prop(
        g.get(1)?.record,
        match (role, good) {
            (0, true) => "exec_gain",
            (0, false) => "exec_loss",
            (_, true) => "discovery_gain",
            (_, false) => "discovery_loss",
        },
    )
}
#[derive(Default)]
struct Sample {
    won: i64,
    sum: i64,
    observed: Vec<Id>,
}
pub fn fit(g: &Graph<'_>) -> R<Write> {
    let mut w = Write::default();
    let mut samples: [Sample; 24] = std::array::from_fn(|_| Sample::default());
    let mut training_work = 0;
    let mut monitoring = 0;
    let mut returned = 0;
    let initial = edge(g, STATES, 12, "Initial")?;
    for u in g.row(DOMAIN_ROOT)?.uses() {
        for slot in [1, 2] {
            let q = edge(g, u.target, slot, "Qualification")?;
            for role in [0, 1] {
                let o = assess(g, u.target, q, role)?;
                check(o.success, "unqualified prior")?;
                training_work += o.work;
            }
        }
    }
    for history in g.row(TRAINING)?.uses() {
        let episode = history.target;
        let subject = edge(g, episode, 0, "Acquisition")?;
        let mut states = [initial; 2];
        for slot in 1..=T {
            let q = edge(g, episode, slot, "Request")?;
            let observed = prop(g.get(edge(g, q, 0, "Assessment")?)?.record, "observed")? == 1;
            for (role, state) in states.iter_mut().enumerate() {
                let o = assess(g, subject, q, role)?;
                monitoring += prop(g.get(q)?.record, "fee")?;
                training_work += o.work;
                let signal = if observed {
                    let sample = &mut samples[(parameter(role, *state) - 1000) as usize];
                    sample.observed.push(q);
                    sample.won += i64::from(o.success);
                    sample.sum += reward(g, role, o.success)?;
                    returned += 1;
                    2 + usize::from(o.success)
                } else {
                    1
                };
                *state = next(g, *state, signal)?;
            }
        }
    }
    w.node(
        1100,
        "Cost",
        &[
            ("calls", training_work),
            ("audit_fees", monitoring),
            ("returned", returned),
        ],
        &[("Lessons", TRAINING)],
    )?;
    for role in [0, 1] {
        for state in 200..212 {
            let id = parameter(role, state);
            let s = &samples[(id - 1000) as usize];
            let mut refs = vec![("State", state), ("Training", 1100)];
            refs.extend(s.observed.iter().map(|&q| ("Evidence", q)));
            w.node(
                id,
                "Estimate",
                &[
                    ("success", s.won),
                    ("support", s.observed.len() as i64),
                    ("utility", s.sum),
                    ("role", role as i64),
                ],
                &refs,
            )?;
        }
    }
    let mut policies = vec![];
    for plan in g.row(PLANS)?.uses() {
        let p = plan.target;
        let spec = g.get(p)?.record;
        let terms = g.get(edge(g, p, 0, "Terms")?)?.record;
        let probe = prop(spec, "probe_after")?;
        for role in [0, 1] {
            for state in 200..212 {
                let r = g.get(state)?.record;
                let age = prop(r, "age")?;
                let bits = prop(r, "bits")?;
                let fresh = age < prop(terms, "expiry")?;
                let fit = parameter(role, state);
                let s = &samples[(fit - 1000) as usize];
                let accept = match prop(spec, "mode")? {
                    0 => false,
                    1 => true,
                    2 => bits & 1 != 0,
                    3 => bits == 3 && fresh,
                    4 => fresh && s.observed.len() as i64 >= prop(terms, "support")? && s.sum > 0,
                    _ => return Err("unknown rule".into()),
                };
                let limit = if probe >= 0 && age >= probe {
                    prop(terms, "fee_limit")?
                } else {
                    -1
                };
                let mut edges = vec![];
                for (sig, label) in ["Idle", "Missing", "Bad", "Good"].into_iter().enumerate() {
                    let transition = if sig == 1 && prop(spec, "impute")? == 1 {
                        2
                    } else {
                        sig
                    };
                    edges.push((label, gate(p, role, next(g, state, transition)?)));
                }
                edges.extend([("Estimate", fit), ("Rule", p), ("State", state)]);
                w.node(
                    gate(p, role, state),
                    "Gate",
                    &[
                        ("role", role as i64),
                        ("accept", i64::from(accept)),
                        ("audit_limit", limit),
                    ],
                    &edges,
                )?;
            }
        }
        let policy = 5000 + p - 300;
        w.node(
            policy,
            "Policy",
            &[],
            &[
                ("Execution", gate(p, 0, initial)),
                ("Discovery", gate(p, 1, initial)),
                ("Rule", p),
            ],
        )?;
        policies.push(("Policy", policy));
    }
    w.node(POLICY_ROOT, "Fitted", &[], &policies)?;
    Ok(w)
}
pub fn audit(g: &Graph<'_>) -> R<J> {
    let mut rows = vec![];
    for role in 0..2 {
        for state in 200..212 {
            let p = g.get(parameter(role, state))?.record;
            let accept = prop(g.get(gate(305, role, state))?.record, "accept")?;
            rows.push(json!([
                role,
                (state - 200) / 3,
                (state - 200) % 3,
                prop(p, "support")?,
                prop(p, "success")?,
                prop(p, "utility")?,
                accept
            ]));
        }
    }
    let c = g.get(1100)?.record;
    Ok(
        json!({"work":prop(c,"calls")?,"audit_cost":prop(c,"audit_fees")?,"returned":prop(c,"returned")?,"estimates":rows}),
    )
}
