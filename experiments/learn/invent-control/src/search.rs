use super::simulator::{Score, Tape};
use knotrail::{ordered2::*, Id, Pin};
use learn_invent_control::*;
use serde::Serialize;
use serde_json::json;
pub type Banks = Vec<Vec<Tape>>;
#[derive(Default, Serialize)]
pub struct Work {
    pub trials: usize,
    pub histories: usize,
    pub steps: usize,
    pub outcomes: Score,
}
#[derive(Serialize, Clone, Debug)]
pub struct Eval {
    pub policy: Policy,
    pub banks: Vec<Score>,
    pub net: i64,
}
impl Eval {
    pub fn measure(policy: Policy, groups: &Banks, work: &mut Work) -> Self {
        work.trials += 1;
        let mut net = 0;
        let mut banks = vec![];
        for group in groups {
            let mut total = Score::default();
            for (j, r) in group.iter().enumerate() {
                let m = r.play(policy, 3, j % 2 == 0).score;
                total.add(m);
                work.histories += 1;
                work.steps += 64;
            }
            net += total.net;
            work.outcomes.add(total);
            banks.push(total);
        }
        Self { policy, banks, net }
    }
    pub fn preserves(&self, base: &Self) -> bool {
        self.banks
            .iter()
            .zip(&base.banks)
            .all(|(a, b)| a.recovered >= b.recovered && a.acquired >= b.acquired)
    }
}
pub fn detect(
    rows: &[Tape],
    base: Policy,
    external: &[usize],
    mode: &str,
) -> (bool, serde_json::Value) {
    let mut counts = [0usize; 16];
    let mut evidence = vec![];
    let mut positives = 0;
    let mut ledger = Score::default();
    for (j, r) in rows.iter().enumerate() {
        let receipt = r.play(base, 3, j % 2 == 0);
        ledger.add(receipt.score);
        if receipt.score.recovered != 0 || j % 4 != 0 || mode == "none" {
            continue;
        }
        let t = if mode == "spot" {
            external[j / 4]
        } else {
            let k = (0..16)
                .filter(|k| !receipt.seen[k * 4])
                .min_by_key(|&k| counts[k])
                .unwrap();
            counts[k] += 1;
            k * 4
        };
        let answer = r.check(t);
        if !receipt.seen[t] {
            positives += answer as usize
        }
        evidence.push([j, t, answer as usize]);
    }
    let open = positives >= 2;
    (
        open,
        json!({"opened":open,"steps":rows.len()*64,"base":ledger,"extra":evidence.len(),"checks":evidence,"positive":positives}),
    )
}
pub fn changes(old: Policy, new: Policy, ids: [Id; 7]) -> R<Vec<Edit>> {
    (0..7)
        .filter(|&i| old[i] != new[i])
        .map(|i| attrs(ids[i], "Audit", &[("time", new[i] as i64)]))
        .collect()
}
pub fn candidates(old: Policy) -> (Vec<Policy>, usize) {
    let mut ps = vec![];
    let mut invalid = 0;
    let mut push = |p| if legal(&p) { ps.push(p) } else { invalid += 1 };
    for i in 0..7 {
        for a in (0..64).step_by(4) {
            if a == old[i] {
                continue;
            }
            let mut p = old;
            p[i] = a;
            push(p);
            for j in i + 1..7 {
                for b in (0..64).step_by(4) {
                    if b != old[j] {
                        let mut q = p;
                        q[j] = b;
                        push(q)
                    }
                }
            }
        }
    }
    ps.sort_by_key(|p| (distance(old, *p), *p));
    (ps, invalid)
}
pub fn distance(a: Policy, b: Policy) -> usize {
    a.iter().zip(b).filter(|(x, y)| **x != *y).count()
}
pub fn rank(e: &Eval, base: &Eval) -> (i64, usize, Policy) {
    (-e.net, distance(e.policy, base.policy), e.policy)
}
pub fn trials(
    store: &mut Store,
    pin: Pin,
    ids: [Id; 7],
    base: Policy,
    groups: &Banks,
    work: &mut Work,
) -> R<(Vec<Eval>, usize)> {
    let (ps, invalid) = candidates(base);
    let mut results = vec![];
    for p in ps {
        let q = commit(store, &[pin], &changes(base, p, ids)?)?.admit(store)?;
        let (actual, _) = read(&Graph::open(store, q)?, ids[0])?;
        assert_eq!(actual, p);
        results.push(Eval::measure(actual, groups, work));
    }
    Ok((results, invalid))
}
pub fn fixed(groups: &Banks, work: &mut Work) -> Vec<Eval> {
    let mut out = vec![];
    for x in 0..14 {
        for y in x + 1..15 {
            for z in y + 1..16 {
                out.push(Eval::measure(
                    [4 * x, 4 * y, 4 * y, 4 * z, 4 * z, 4 * z, 4 * z],
                    groups,
                    work,
                ));
            }
        }
    }
    out
}
