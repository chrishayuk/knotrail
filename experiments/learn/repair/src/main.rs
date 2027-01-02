//! The model is two conditional uses, each bound to an explicit role.
mod search;
use knotrail::{ordered2::*, Id};
use learn_invent_control::*;
use search::{Rule, Task, TESTS};
use serde_json::{json, Value as J};
use std::path::Path;
const BR: &str = "repair/study";
fn write(path: &Path, t: Task, fit: search::Trial) -> R<()> {
    let r = fit.solution.ok_or("unresolved")?;
    let mut repo = Repository::create(path, Durability::Device)?;
    let s = repo.load(Verify::Now)?;
    let mut e = vec![
        attrs(1, "CoalesceEqualClocks", &[("execute", 0), ("promote", 0)])?,
        row(
            1,
            &[
                (2, "Keep"),
                (3, "Offer"),
                (6, "SourceContract"),
                (8, "AcquiredBy"),
            ],
        )?,
        attrs(
            6,
            "PreserveEveryUse",
            &[("cap", t.cap as i64), ("horizon", 64)],
        )?,
        row(
            6,
            &[(10, "Incumbent"), (20, "Proposal"), (7, "RequiredChild")],
        )?,
        attrs(7, "Pulse", &[("length", 3)])?,
        row(7, &[(23, "StartsAt")])?,
    ];
    for (k, name) in ["Incumbent", "Proposal"].iter().enumerate() {
        let i = k as Id;
        e.extend([
            attrs(2 + i, "GuardedRead", &[])?,
            row(2 + i, &[(4 + i, "When"), (10 + i * 10, name)])?,
            attrs(4 + i, TESTS[r[k]], &[])?,
        ]);
    }
    e.extend(graph(t.base, [10, 11, 12, 13, 14, 15, 16])?);
    e.extend(graph(t.change, [20, 21, 22, 23, 24, 25, 26])?);
    let mut chain = vec![(6, "Contract")];
    e.push(attrs(
        8,
        "CounterexampleSearch",
        &[
            ("attempts", fit.proposed as i64),
            ("checks", fit.verifications as i64),
            ("transitions", fit.transitions as i64),
            ("ticks", fit.ticks as i64),
        ],
    )?);
    for (i, (pair, tape)) in fit.refuted.iter().enumerate() {
        let id = 100 + i as Id * 100;
        chain.push((id, "Reject"));
        let mut ports = vec![(id + 1, "Keep"), (id + 2, "Offer")];
        e.extend([
            attrs(id, "Counterexample", &[])?,
            attrs(id + 1, TESTS[pair[0]], &[])?,
            attrs(id + 2, TESTS[pair[1]], &[])?,
        ]);
        for tick in 0..64 {
            if tape & (1u64 << tick) != 0 {
                let bit = id + 3 + tick;
                e.push(attrs(bit, "Positive", &[("time", tick as i64)])?);
                ports.push((bit, "Observed"));
            }
        }
        e.push(row(id, &ports)?);
    }
    e.push(row(8, &chain)?);
    let c = commit(&s, &[], &e)?;
    println!("{}", hex(repo.publish(BR, &c, &[])?));
    Ok(())
}
fn load(path: &Path, cut: bool) -> R<(String, Task, Rule)> {
    let repo = Repository::open(path, Durability::Device)?;
    let s = repo.load(Verify::Now)?;
    let h = repo.head(BR)?.ok_or("absent")?;
    let g = Graph::open(&s, h)?;
    let root = g.get(1)?.record;
    assert_eq!(root.label, "CoalesceEqualClocks");
    assert_eq!((int(root, "execute")?, int(root, "promote")?), (0, 0));
    let scope = link(&g, 1, "SourceContract")?;
    let spec = g.get(scope)?.record;
    assert_eq!(spec.label, "PreserveEveryUse");
    assert_eq!(int(spec, "horizon")?, 64);
    let mut trees = [[0; 7]; 2];
    let mut rule = [0; 2];
    for (k, (arm, role)) in [("Keep", "Incumbent"), ("Offer", "Proposal")]
        .iter()
        .enumerate()
    {
        let id = link(&g, 1, arm)?;
        assert_eq!(g.get(id)?.record.label, "GuardedRead");
        let def = link(&g, id, role)?;
        assert_eq!(link(&g, scope, role)?, def);
        let (tree, nodes) = read(&g, def)?;
        trees[k] = tree;
        if k == 1 {
            let p = link(&g, scope, "RequiredChild")?;
            assert_eq!(g.get(p)?.record.label, "Pulse");
            assert_eq!(int(g.get(p)?.record, "length")?, 3);
            assert_eq!(link(&g, p, "StartsAt")?, nodes[3]);
        }
        let gate = link(&g, id, "When")?;
        if cut && k == 1 {
            return Err("missing guard".into());
        }
        let label = g.get(gate)?.record.label;
        rule[k] = TESTS
            .iter()
            .position(|s| *s == label)
            .ok_or("unknown guard")?;
    }
    let task = Task {
        base: trees[0],
        change: trees[1],
        cap: int(spec, "cap")?.try_into()?,
        swap: false,
    };
    if inconsistent_evidence(&g, task, rule)? {
        return Err("inconsistent acquisition".into());
    }
    Ok((hex(h), task, rule))
}
fn inconsistent_evidence(g: &Graph, t: Task, r: Rule) -> R<bool> {
    let history = link(g, 1, "AcquiredBy")?;
    let evidence = g.row(history)?;
    let mut checked = 0;
    for edge in evidence
        .uses()
        .iter()
        .filter(|e| e.record.label == "Reject")
    {
        let id = edge.target;
        let mut pair = [0; 2];
        for (k, key) in ["Keep", "Offer"].iter().enumerate() {
            let tag = g.get(link(g, id, key)?)?.record.label;
            pair[k] = TESTS.iter().position(|s| *s == tag).ok_or("guard")?;
        }
        let mut bits = 0;
        for bit in g
            .row(id)?
            .uses()
            .iter()
            .filter(|e| e.record.label == "Observed")
        {
            let time = int(g.get(bit.target)?.record, "time")?;
            if !(0..64).contains(&time) {
                return Err("time".into());
            }
            bits |= 1u64 << time;
        }
        if t.example(pair, bits, &mut 0) || !t.example(r, bits, &mut 0) {
            return Ok(true);
        }
        checked += 1;
    }
    Ok(checked + 1 != int(g.get(history)?.record, "checks")?)
}
fn main() -> R<()> {
    let args: Vec<_> = std::env::args().collect();
    let path = Path::new(&args[2]);
    if args[1] == "fit" {
        let (base, change): (Policy, Policy) = serde_json::from_reader(std::io::stdin())?;
        if !legal(&base) || !legal(&change) || base[3] >= change[3] {
            return Err("scope".into());
        }
        let task = Task {
            base,
            change,
            cap: 4,
            swap: false,
        };
        let fit = task.fit(None, true, false);
        return write(path, task, fit);
    }
    let (pin, t, r) = load(path, args[1] == "cut")?;
    let proposals: Vec<Policy> = serde_json::from_reader(std::io::stdin())?;
    if proposals[0] != t.change {
        return Err("mismatched teaching".into());
    }
    let mut trials = vec![];
    for (i, q) in proposals.into_iter().enumerate() {
        // Perturb all seven times. Alternating input ports change the physical
        // representation while semantic roles stay visible to both methods.
        for shift in [0, 4, 8, 12] {
            let base = t.base.map(|x| x - shift);
            let change = q.map(|x| x - shift);
            assert!(legal(&base) && legal(&change) && base[3] < change[3]);
            for cap in [3, 4] {
                let task = Task {
                    base,
                    change,
                    cap,
                    swap: (i + shift / 4) % 2 == 1,
                };
                trials.push(task.compare(r));
            }
        }
    }
    // Post-fit stress test. A new clock can immediately follow a read.
    // This is intentionally outside the original four-tick grid.
    let mut adjacent = t;
    adjacent.change[3] = t.base[3] + 1;
    let result: J =
        json!({"adjacent":adjacent.compare(r),"pin":pin,"rules":TESTS,"repair":r,"trials":trials});
    println!("{result}");
    Ok(())
}
