use super::*;
use fixture::*;
use learn_trust::{advance, decide, start, Action, Decision, Observation, Role};
use serde::Serialize;

#[derive(Clone, Copy, Default)]
struct Turn {
    action: i64,
    fee: i64,
    signal: i64,
    utility: i64,
    work: i64,
    op: Id,
    output: i64,
    matching: i64,
    good: bool,
}
fn deliver(g: &Graph<'_>, d: &Decision, subject: Id) -> R<(Turn, Observation)> {
    let mut t = Turn::default();
    if d.action() == Action::Decline {
        return Ok((t, Observation::Idle));
    }
    let i = usize::from(d.role() == Role::Discovery);
    let o = assess(g, subject, d.request(), i)?;
    let observed = prop(
        g.get(edge(g, d.request(), 0, "Assessment")?)?.record,
        "observed",
    )? == 1;
    t.action = if d.action() == Action::Use { 1 } else { 2 };
    t.fee = d.charged();
    t.utility = if d.action() == Action::Use {
        train::reward(g, i, o.success)?
    } else {
        -t.fee
    };
    t.work = o.work;
    t.signal = if !observed {
        1
    } else {
        2 + i64::from(o.success)
    };
    t.output = o.output;
    t.matching = o.matching;
    t.good = o.success;
    t.op = o.candidate;
    Ok((
        t,
        if !observed {
            Observation::Missing
        } else if o.success {
            Observation::Success
        } else {
            Observation::Failure
        },
    ))
}

#[derive(Clone, Copy, Default, Serialize)]
struct Summary {
    decisions: i64,
    pairs: [i64; 4],
    use_count: [i64; 2],
    correct: [i64; 2],
    declined: [i64; 2],
    audited: [i64; 2],
    missing: [i64; 2],
    contrary: [i64; 2],
    work: [i64; 2],
    fees: [i64; 2],
    gross: [i64; 2],
    loss: [i64; 2],
    net: [i64; 2],
    child_fits: i64,
    held_hits: i64,
    held_qualified: i64,
    visible_children: i64,
    phases: [[i64; 2]; 3],
}
impl Summary {
    fn add(&mut self, x: [Turn; 2], t: usize) {
        self.decisions += 1;
        self.pairs[usize::from(x[0].action == 1) + 2 * usize::from(x[1].action == 1)] += 1;
        for (i, r) in x.iter().enumerate() {
            self.use_count[i] += i64::from(r.action == 1);
            self.correct[i] += i64::from(r.action == 1 && r.good);
            self.audited[i] += i64::from(r.action == 2);
            self.declined[i] += i64::from(r.action != 1);
            self.missing[i] += i64::from(r.signal == 1);
            self.contrary[i] += i64::from(r.signal == 2);
            self.work[i] += r.work;
            self.fees[i] += r.fee;
            self.gross[i] += r.utility.max(0);
            self.loss[i] += (-r.utility).max(0);
            self.net[i] += r.utility;
            self.phases[t / 6][i] += r.utility;
        }
        if x[1].action == 1 {
            self.child_fits += 1;
            self.held_hits += x[1].matching;
            self.held_qualified += i64::from(x[1].good);
            self.visible_children += i64::from(x[1].signal == 3);
        }
    }
}

fn evidence(w: &mut Write, id: Id, q: Id, gates: [Id; 2], after: [Id; 2], v: [Turn; 2]) -> R<()> {
    let [e, d] = v;
    let mut edges = vec![
        ("Request", q),
        ("Execution", gates[0]),
        ("Discovery", gates[1]),
        ("NextExecution", after[0]),
        ("NextDiscovery", after[1]),
    ];
    if e.op != 0 {
        edges.push((
            if e.action == 1 {
                "Execute"
            } else {
                "AuditExecutable"
            },
            e.op,
        ));
    }
    if d.op != 0 {
        edges.push((
            if d.action == 2 {
                "AuditOffer"
            } else if d.signal == 3 {
                "QualifiedChild"
            } else {
                "Proposal"
            },
            d.op,
        ));
    }
    w.node(
        id,
        "Turn",
        &[
            ("execute", e.action),
            ("promote", d.action),
            ("execution_sign", e.signal),
            ("discovery_sign", d.signal),
            ("direct", e.output),
            ("child", d.output),
            ("held_hits", d.matching),
            ("direct_fee", e.fee),
            ("child_fee", d.fee),
            ("direct_utility", e.utility),
            ("child_utility", d.utility),
            ("calls", e.work + d.work),
        ],
        &edges,
    )
}

pub fn score(g: &Graph<'_>) -> R<(Write, J)> {
    let mut w = Write::default();
    let mut reports = json!({});
    let mut histories = vec![];
    let mut totals = vec![vec![0; POLICIES.len()]; g.row(EXAM)?.uses().len()];
    for (i, p) in g.row(POLICY_ROOT)?.uses().iter().enumerate() {
        let policy = p.target;
        let name = g.get(edge(g, policy, 2, "Rule")?)?.record.label;
        let mut all = Summary::default();
        let mut domains = [Summary::default(); 3];
        let mut panels = [Summary::default(); 8];
        let mut report = json!({});
        for (index, stream) in g.row(EXAM)?.uses().iter().enumerate() {
            let id = stream.target;
            let meta = g.get(id)?.record;
            let dom = prop(meta, "domain")? as usize;
            let panel = prop(meta, "panel")? as usize;
            let subject = edge(g, id, 0, "Acquisition")?;
            let mut row = vec![("Policy", policy), ("Episode", id)];
            let mut cursor = [
                start(g, policy, Role::Execution, id)?,
                start(g, policy, Role::Discovery, id)?,
            ];
            let mut example = vec![];
            let mut delays = [[None; 2]; 2];
            for t in 0..T {
                let q = edge(g, id, t + 1, "Request")?;
                let before = [cursor[0].gate(), cursor[1].gate()];
                let decisions = [decide(g, &cursor[0], q)?, decide(g, &cursor[1], q)?];
                let mut turns = [Turn::default(); 2];
                for (role, d) in decisions.iter().enumerate() {
                    let (turn, observation) = deliver(g, d, subject)?;
                    turns[role] = turn;
                    cursor[role] = advance(g, d, observation)?;
                    if (6..12).contains(&t) && turn.action != 1 && delays[0][role].is_none() {
                        delays[0][role] = Some(t - 6);
                    }
                    if t >= 12 && turn.action == 1 && delays[1][role].is_none() {
                        delays[1][role] = Some(t - 12);
                    }
                }
                let after = [cursor[0].gate(), cursor[1].gate()];
                all.add(turns, t);
                domains[dom].add(turns, t);
                panels[panel].add(turns, t);
                totals[index][i] += turns[0].utility + turns[1].utility;
                let event = 20000 + histories.len() as Id * 32 + t as Id;
                evidence(&mut w, event, q, before, after, turns)?;
                row.push(("Decision", event));
                if dom == 0 && prop(meta, "seed")? == 0 && matches!(name, "Probe" | "Impute") {
                    example.push(json!([
                        q,
                        turns[0].action,
                        turns[1].action,
                        turns[0].signal,
                        turns[1].signal,
                        before,
                        after
                    ]));
                }
            }
            if dom == 0 && prop(meta, "seed")? == 0 {
                if !example.is_empty() {
                    report["sample"][PANELS[panel]] = json!(example);
                }
                if panel == 1 {
                    report["reversal_delays"] = json!(delays);
                }
            }
            let history = 12000 + histories.len() as Id;
            w.node(history, "History", &[], &row)?;
            histories.push(("History", history));
        }
        report["all"] = json!(all);
        for (j, panel) in panels.iter().enumerate() {
            report["panels"][PANELS[j]] = json!(panel);
        }
        for (j, d) in domains.iter().enumerate() {
            report["domains"][DOMAINS[j]] = json!(d);
        }
        reports[name] = report;
    }
    w.node(OUTPUT, "Records", &[], &histories)?;
    let mut ledger = vec![];
    for (i, t) in totals.iter().enumerate() {
        ledger.push(json!([7000 + i, t]));
    }
    Ok((
        w,
        json!({"policies":reports,"ordering":POLICIES,"scores":ledger,"histories":histories.len()}),
    ))
}
