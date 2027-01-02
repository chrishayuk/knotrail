//! Compile a selected difference into ordered, portable Core edits.
use super::search::{changes, Eval};
use knotrail::{ordered2::*, Id, Pin};
use learn_invent_control::*;
use serde_json::json;
pub fn record(e: &mut Vec<Edit>, id: Id, v: &Eval) -> R<()> {
    let mut fields = vec![("net", v.net)];
    let keys = ["t0", "t1", "t2", "t3", "t4", "t5", "t6"];
    fields.extend(keys.into_iter().zip(v.policy.map(|x| x as i64)));
    e.push(attrs(id, "Trial", &fields)?);
    let mut refs = vec![];
    for (j, m) in v.banks.iter().enumerate() {
        let k = id * 10 + j as Id;
        e.push(attrs(
            k,
            "Bank",
            &[
                ("net", m.net),
                ("recoveries", m.recovered),
                ("children", m.acquired),
                ("audits", m.audits),
                ("uses", m.uses),
            ],
        )?);
        refs.push((k, "Measured"));
    }
    e.push(row(id, &refs)?);
    Ok(())
}
pub struct Decision<'a> {
    pub base: &'a Eval,
    pub trials: &'a [Eval],
    pub selected: usize,
    pub check: &'a Eval,
    pub before: &'a Eval,
    pub granted: bool,
    pub evidence: &'a serde_json::Value,
}
pub fn receipt(d: Decision, ids: [Id; 7]) -> R<Vec<Edit>> {
    let mut e = vec![];
    let base = d.base.policy;
    let new = d.check.policy;
    let mut refs = vec![
        (ids[0], "Incumbent"),
        (1000, "OriginalFit"),
        (1001, "Before"),
        (1002, "After"),
        (2000 + d.selected as Id, "Proposed"),
    ];
    record(&mut e, 1000, d.base)?;
    record(&mut e, 1001, d.before)?;
    record(&mut e, 1002, d.check)?;
    for (i, v) in d.trials.iter().enumerate() {
        let id = 2000 + i as Id;
        record(&mut e, id, v)?;
        refs.push((id, "Considered"));
    }
    for (i, v) in d.evidence["checks"].as_array().unwrap().iter().enumerate() {
        let id = 500 + i as Id;
        e.push(attrs(
            id,
            "Check",
            &[
                ("episode", v[0].as_i64().unwrap()),
                ("step", v[1].as_i64().unwrap()),
                ("observed", v[2].as_i64().unwrap()),
            ],
        )?);
        refs.push((id, "Probe"));
    }
    for i in 0..7 {
        if base[i] != new[i] {
            let id = 100 + i as Id;
            e.push(attrs(
                id,
                "ReplaceSlot",
                &[
                    ("address", i as i64),
                    ("from", (base[i] / 4) as i64),
                    ("to", (new[i] / 4) as i64),
                ],
            )?);
            e.push(row(id, &[(ids[i], "OriginalSite")])?);
            refs.push((id, "Apply"));
        }
    }
    e.push(attrs(
        90,
        "Qualification",
        &[
            ("permitted", d.granted as i64),
            ("positive", d.evidence["positive"].as_i64().unwrap()),
        ],
    )?);
    e.push(row(90, &refs)?);
    Ok(e)
}
pub fn program(g: &Graph) -> R<Vec<(usize, usize, usize)>> {
    let mut ops = vec![];
    for u in g.row(90)?.uses() {
        if u.record.label == "Apply" {
            let r = g.get(u.target)?.record;
            if r.label != "ReplaceSlot" {
                return Err("unexpected operation".into());
            }
            let k = int(r, "address")? as usize;
            let from = int(r, "from")? as usize;
            let to = int(r, "to")? as usize;
            if k >= 7 || from >= 16 || to >= 16 {
                return Err("invalid instruction".into());
            }
            ops.push((k, from * 4, to * 4));
        }
    }
    Ok(ops)
}
pub fn apply(
    p: Policy,
    ops: &[(usize, usize, usize)],
    budget: usize,
    cut: Option<usize>,
) -> Option<Policy> {
    let mut q = p;
    for (i, &(site, from, to)) in ops.iter().enumerate() {
        if Some(i) == cut {
            continue;
        }
        if site >= (1 << budget) - 1 || q[site] != from {
            return None;
        }
        q[site] = to;
    }
    legal(&q).then_some(q)
}
pub fn reapply(g: &Graph) -> R<(Policy, Policy, bool, serde_json::Value)> {
    let (base, _) = read(g, link(g, 90, "Incumbent")?)?;

    let ops = program(g)?;
    let target = apply(base, &ops, 3, None).ok_or("precondition")?;
    let grant = verify_decision(g, base, target)?;
    let ids = [900, 414, 44, 313, 825, 1234, 987];
    let mut s = Store::new();
    let root = commit(&s, &[], &graph(base, ids)?)?.admit(&mut s)?;
    let (p, layout) = read(&Graph::open(&s, root)?, ids[0])?;
    let mut edits = vec![];
    for i in 0..=ops.len() {
        let Some(q) = apply(p, &ops, 3, Some(i)) else {
            edits.push(json!(null));
            continue;
        };
        let (future, back) = if p == q {
            (root, root)
        } else {
            let x = commit(&s, &[root], &changes(p, q, layout)?)?.admit(&mut s)?;
            let back = commit(&s, &[x], &changes(q, p, layout)?)?.admit(&mut s)?;
            (x, back)
        };
        assert_eq!(
            Graph::open(&s, back)?.state(),
            Graph::open(&s, root)?.state()
        );
        let (actual, _) = read(&Graph::open(&s, future)?, ids[0])?;
        assert_eq!(q, actual);
        edits.push(json!({"policy":actual,"pin":hex(future),"back":hex(back)}));
    }
    assert!(!ops.is_empty() && apply(target, &ops, 3, None).is_none());
    Ok((
        base,
        target,
        grant,
        json!({"ops":ops,"cuts_then_full":edits,"root":hex(root),"repeat_refused":true}),
    ))
}
pub fn persist(repo: &mut Repository, store: &mut Store, root: Pin, edits: &[Edit]) -> R<Pin> {
    let c = commit(store, &[root], edits)?;
    repo.publish("study", &c, &[])?;
    Ok(c.admit(store)?)
}

// Reconstruct the qualification from the two independent comparisons.
// The graph is the authority for this scoped research decision.
pub fn verify_decision(g: &Graph, p: Policy, q: Policy) -> R<bool> {
    let read_trial = |role: &str| -> R<Eval> {
        let id = link(g, 90, role)?;
        let r = g.get(id)?.record;
        let mut policy = [0; 7];
        for (i, t) in policy.iter_mut().enumerate() {
            *t = int(r, &format!("t{i}"))?.try_into()?;
        }
        let mut banks = vec![];
        for u in g.row(id)?.uses() {
            let b = g.get(u.target)?.record;
            if u.record.label != "Measured" || b.label != "Bank" {
                return Err("bank link".into());
            }
            banks.push(super::simulator::Score {
                net: int(b, "net")?,
                recovered: int(b, "recoveries")?,
                acquired: int(b, "children")?,
                ..Default::default()
            });
        }
        let net = int(r, "net")?;
        if banks.len() != 3 || net != banks.iter().map(|b| b.net).sum::<i64>() {
            return Err("trial inconsistent".into());
        }
        Ok(Eval { policy, banks, net })
    };
    let a = read_trial("OriginalFit")?;
    let b = read_trial("Proposed")?;
    let c = read_trial("Before")?;
    let d = read_trial("After")?;
    if a.policy != p || c.policy != p || b.policy != q || d.policy != q {
        return Err("different programme".into());
    }
    let verdict = b.preserves(&a) && d.preserves(&c) && b.net > a.net && d.net > c.net;
    let r = g.get(90)?.record;
    if int(r, "positive")? < 2 || int(r, "permitted")? != i64::from(verdict) {
        return Err("invalid qualification".into());
    }
    Ok(verdict)
}
