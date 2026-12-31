mod forward;
// Experimental graph learner and cold replay. The decision has no live grant.
#[allow(dead_code)]
#[path = "../../invent-control/src/simulator.rs"]
mod simulator;
use knotrail::{ordered2::*, Id};
use learn_invent_control::*;
use serde::Deserialize;
use serde_json::json;
use std::{
    io::{self, BufRead},
    path::Path,
};
const NAME: &str = "preserve";
fn base() -> Policy {
    let a: serde_json::Value =
        serde_json::from_str(include_str!("../../invent-control/original.json")).unwrap();
    serde_json::from_value(a["policy"].clone()).unwrap()
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Witness {
    q: Policy,
    cyclic: bool,
    onset: usize,
    bits: u64,
    before: usize,
    after: usize,
}
fn replay() -> R<()> {
    let mut count = 0;
    let mut hidden = 0;
    let mut continuing = 0;
    for line in io::stdin().lock().lines() {
        let w: Witness = serde_json::from_str(&line?)?;
        assert!(legal(&w.q) && (12..=36).contains(&w.onset));
        let bits: Vec<_> = (0..64)
            .map(|t| {
                let v = ((w.bits >> t) & 1) as usize;
                assert!(v == 0 || (t >= w.onset && (!w.cyclic || (t - w.onset) % 16 < 8)));
                v
            })
            .collect();
        let tape: simulator::Tape = serde_json::from_value(json!(bits))?;
        for (q, m) in [(base(), w.before), (w.q, w.after)] {
            let r = tape.play(q, 3, true);
            // A time present in another branch is not necessarily an audit.
            let mut i = 0;
            let mut paid = 0u64;
            for _ in 0..3 {
                paid |= 1 << q[i];
                i = 2 * i + 1 + bits[q[i]];
            }
            let mut mask = 0;
            for (t, &bit) in bits.iter().enumerate() {
                if r.seen[t] && paid & (1 << t) == 0 && bit == 1 {
                    mask |= 1 << (t % 2)
                }
            }
            assert_eq!(mask, m);
            assert_eq!(
                (r.score.recovered, r.score.acquired),
                (i64::from(m != 0), i64::from(m == 3))
            );
        }
        let loss = (w.before != 0 && w.after == 0) || (w.before == 3 && w.after != 3);
        let extension = (0..2).any(|k| w.before | (1 << k) == 3 && w.after | (1 << k) != 3);
        assert!(loss || extension);
        hidden += usize::from(!loss && extension);
        continuing += usize::from(extension);
        count += 1;
    }
    println!(
        "{}",
        json!({"replayed":count,"extra_lesson_loss":continuing,"latent_only":hidden})
    );
    Ok(())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Train {
    attrs: [i64; 7],
    label: i64,
}
#[derive(Deserialize)]
struct Step {
    rule: i64,
    path: Vec<usize>,
}
fn fit(path: &Path, proof: &Path) -> R<()> {
    let mut costs = [0i64; 7];
    let mut n = 0;
    for line in io::stdin().lock().lines() {
        let x: Train = serde_json::from_str(&line?)?;
        for (c, v) in costs.iter_mut().zip(x.attrs) {
            *c += i64::from(v != x.label)
        }
        n += 1
    }
    assert!(n > 0);
    let best = costs.iter().min().unwrap();
    let mut edits = vec![attrs(
        1,
        "ComparisonFit",
        &[("examples", n), ("errors", *best)],
    )?];
    let mut chosen = vec![];
    for (i, c) in costs.into_iter().enumerate() {
        let id = 10 + i as Id;
        edits.push(attrs(
            id,
            "Predicate",
            &[("column", i as i64), ("errors", c)],
        )?);
        edits.push(row(id, &[(1, "Fit")])?);
        if c == *best {
            chosen.push((id, "Requires"))
        }
    }
    edits.push(attrs(2, "Intersection", &[("size", chosen.len() as i64)])?);
    edits.push(row(2, &chosen)?);
    // Judgement, lifecycle, validity and permissions are independent dimensions.
    edits.push(attrs(
        3,
        "Review",
        &[
            ("resolved", 0),
            ("provisional", 1),
            ("valid", 1),
            ("execute", 0),
            ("promote", 0),
        ],
    )?);
    edits.push(row(3, &[(2, "Examines")])?);
    let steps: Vec<Step> = serde_json::from_reader(std::fs::File::open(proof)?)?;
    edits.push(attrs(30, "Proof", &[("steps", steps.len() as i64)])?);
    let mut last = 30;
    let mut paths = std::collections::BTreeMap::<Id, Vec<_>>::new();
    for (i, step) in steps.iter().enumerate() {
        let id = 100 + i as Id * 100;
        assert!(step.path.len() < 90 && step.path.iter().all(|&v| v <= 1));
        edits.push(attrs(
            id,
            "Rewrite",
            &[("rule", step.rule), ("depth", step.path.len() as i64)],
        )?);
        paths.entry(last).or_default().push((id, "Next"));
        last = id;
        let mut from = id;
        for (j, &port) in step.path.iter().enumerate() {
            let to = id + 1 + j as Id;
            edits.push(attrs(to, "Address", &[("port", port as i64)])?);
            paths.entry(from).or_default().push((to, "Descend"));
            from = to;
        }
    }
    for (source, targets) in paths {
        edits.push(row(source, &targets)?);
    }
    let mut repo = Repository::create(path, Durability::Device)?;
    let s = Store::new();
    let change = commit(&s, &[], &edits)?;
    let pin = repo.publish(NAME, &change, &[])?;
    println!("{}", json!({"pin":hex(pin),"costs":costs,"n":n}));
    Ok(())
}
fn predict(path: &Path) -> R<()> {
    let repo = Repository::open(path, Durability::Device)?;
    let s = repo.load(Verify::Now)?;
    let pin = repo.head(NAME)?.ok_or("missing")?;
    let g = Graph::open(&s, pin)?;
    let mut cols = vec![];
    for u in g.row(2)?.uses() {
        assert_eq!(u.record.label, "Requires");
        cols.push(int(g.get(u.target)?.record, "column")? as usize);
    }
    assert!(!cols.is_empty() && cols.len() == int(g.get(2)?.record, "size")? as usize);
    let mut steps = vec![];
    let mut id = 30;
    for _ in 0..int(g.get(30)?.record, "steps")? {
        id = link(&g, id, "Next")?;
        let r = g.get(id)?.record;
        let mut path = vec![];
        let mut addr = id;
        for _ in 0..int(r, "depth")? {
            addr = link(&g, addr, "Descend")?;
            path.push(int(g.get(addr)?.record, "port")?)
        }
        steps.push(json!({"rule":int(r,"rule")?,"path":path}));
    }
    let mut votes = Vec::new();
    for line in io::stdin().lock().lines() {
        let xs: [i64; 7] = serde_json::from_str(&line?)?;
        votes.push(cols.iter().all(|&i| xs[i] == 1));
    }
    println!(
        "{}",
        json!({"pin":hex(pin),"cols":cols,"steps":steps,"predictions":votes})
    );
    Ok(())
}
fn main() -> R<()> {
    let a: Vec<_> = std::env::args().collect();
    match a[1].as_str() {
        "fit" => fit(Path::new(&a[2]), Path::new(&a[3])),
        "cold" => predict(Path::new(&a[2])),
        "forward" => forward::run(),
        "replay" => replay(),
        _ => Err("unknown".into()),
    }
}
