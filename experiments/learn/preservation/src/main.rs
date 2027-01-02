#[path = "../../judgement/src/policy.rs"]
#[allow(dead_code)]
mod policy;
mod recovery;
#[path = "../../invent-control/src/search.rs"]
#[allow(dead_code)]
mod search;
#[path = "../../invent-control/src/simulator.rs"]
#[allow(dead_code)]
mod simulator;
use learn_invent_control::*;
use policy::*;
use serde_json::{json, Value};
use simulator::{Score, Tape};
use std::io::{self, BufRead};

fn decode(raw: [Vec<u64>; 3]) -> Banks {
    raw.map(|v| {
        v.into_iter()
            .map(|x| {
                serde_json::from_value::<Tape>(json!((0..64)
                    .map(|t| ((x >> t) & 1) as u8)
                    .collect::<Vec<_>>()))
                .unwrap()
            })
            .collect()
    })
}
fn origin() -> Policy {
    let v: Value =
        serde_json::from_str(include_str!("../../invent-control/original.json")).unwrap();
    serde_json::from_value(v["policy"].clone()).unwrap()
}
fn path(t: &Tape, p: Policy) -> (usize, usize) {
    let mut key = 0;
    let mut i = 0;
    for _ in 0..3 {
        // Only incumbent paid observations are available here.
        let sign = t.check(p[i]) as usize;
        key = key * 2 + sign;
        i = i * 2 + 1 + sign;
    }
    let active_mask = 1 | (1 << (1 + (key >> 2))) | (1 << (3 + (key >> 1)));
    (key, active_mask)
}
fn difference(p: Policy, q: Policy) -> usize {
    (0..7).map(|i| usize::from(p[i] != q[i]) << i).sum()
}
fn changed(a: Score, b: Score) -> bool {
    a.recovered != b.recovered || a.acquired != b.acquired
}
fn apply_diff(v: &mut Pair, k: usize, x: Score, y: Score) {
    v.delta += y.net - x.net;
    if k == 2 {
        v.effect += y.acquired - x.acquired
    } else {
        for (j, d) in [y.recovered - x.recovered, y.acquired - x.acquired]
            .into_iter()
            .enumerate()
        {
            v.protected[2 * k + j] += d;
            v.discordant[2 * k + j] += d.abs();
        }
    }
}
fn panel(banks: Banks) -> Value {
    let p = origin();
    let (ps, _) = search::candidates(p);
    let prior = banks.each_ref().map(|b| {
        b.iter()
            .enumerate()
            .map(|(i, t)| (t.play(p, 3, i % 2 == 0).score, path(t, p)))
            .collect::<Vec<_>>()
    });
    let mut data = vec![];
    for &q in &ps {
        let mask = difference(p, q);
        let mut stats = [Pair::default(); 3];
        let mut blind = Pair::default();
        let mut challenges = [[0i64; 6]; 3];
        let mut work = [0i64; 3];
        for k in 0..3 {
            let b = &banks[k];
            assert_eq!(b.len(), 2048);
            let mut seen = [0; 8];
            let mut hits = [0; 8];
            let mut potential = vec![];
            for i in 0..128 {
                let (x, (key, _)) = prior[k][i];
                let y = b[i].play(q, 3, i % 2 == 0).score;
                seen[key] += 1;
                hits[key] += i64::from(changed(x, y));
                apply_diff(&mut stats[0], k, x, y);
                work[0] += y.uses;
            }
            // The supplied order is random. Freeze choices before any challenge outcome.
            let mut eligible = (128..640)
                .filter(|&i| prior[k][i].1 .1 & mask != 0)
                .collect::<Vec<_>>();
            let quota = 64.min(eligible.len());
            if k < 2 {
                potential.push((128..128 + quota).collect::<Vec<_>>());
                potential.push(eligible[..quota].to_vec());
                eligible.sort_by_key(|&i| {
                    let key = prior[k][i].1 .0;
                    -((hits[key] + 1) * 1000000 / (seen[key] + 2))
                });
                potential.push(eligible[..quota].to_vec());
            }
            let mut flags = [0u8; 640];
            for (j, v) in potential.iter().enumerate() {
                for &i in v {
                    flags[i] |= 1 << j
                }
            }
            for i in 128..2048 {
                let (x, (_, route)) = prior[k][i];
                let y = b[i].play(q, 3, i % 2 == 0).score;
                let phase = if i < 640 { 1 } else { 2 };
                work[phase] += y.uses;
                apply_diff(&mut stats[phase], k, x, y);
                if i >= 640 {
                    apply_diff(&mut blind, k, x, y);
                    continue;
                }
                if route & mask == 0 {
                    assert_eq!(x, y);
                }
                if k == 2 {
                    continue;
                }
                for (j, v) in challenges.iter_mut().enumerate() {
                    v[4] += i64::from(route & mask == 0);
                    v[5] += i64::from(changed(x, y));
                    if flags[i] & (1 << j) != 0 {
                        v[0] += 1;
                        v[1] += i64::from(changed(x, y));
                        v[2] += i64::from(y.acquired < x.acquired || y.recovered < x.recovered);
                        v[3] += y.uses;
                    }
                }
            }
        }
        stats[0].n = 128;
        stats[1].n = 512;
        stats[2].n = 1408;
        blind.n = 1408;
        let mut acc = Pair::default();
        for v in &mut stats {
            acc.merge(*v);
            *v = acc;
        }
        data.push(json!({"stages":stats,"blind":blind,"challenge":challenges,"uses":work}));
    }
    json!({"policies":ps,"rows":data,"prior_uses":prior.iter().flatten().map(|x|x.0.uses).sum::<i64>()})
}
fn main() -> R<()> {
    let a: Vec<_> = std::env::args().collect();
    let lines = io::stdin().lock().lines();
    match a[1].as_str() {
        "panel" => {
            for line in lines {
                println!("{}", panel(decode(serde_json::from_str(&line?)?)));
            }
        }
        "recover" => recovery::run(&a, lines)?,
        "cold" => recovery::cold(&a)?,
        _ => return Err("mode".into()),
    }
    Ok(())
}

#[test]
fn route_excludes_unobserved_branches() {
    let p = origin();
    for k in 0..8 {
        let mask = 1 | (1 << (1 + (k >> 2))) | (1 << (3 + (k >> 1)));
        let mut bits = vec![0; 64];
        let mut i = 0;
        for j in (0..3).rev() {
            let b = (k >> j) & 1;
            bits[p[i]] = b;
            i = 2 * i + 1 + b;
        }
        for hide in [0, 1] {
            for (j, b) in bits.iter_mut().enumerate() {
                if !(0..7).any(|v| mask & (1 << v) != 0 && p[v] == j) {
                    *b = hide
                }
            }
            let t = serde_json::from_value(json!(bits)).unwrap();
            assert_eq!(path(&t, p), (k, mask));
        }
    }
}
#[test]
fn distinguish_recovery_and_acquisition() {
    let x = Score::default();
    for y in [Score { recovered: 1, ..x }, Score { acquired: 1, ..x }] {
        assert!(changed(x, y))
    }
    assert!(!changed(x, Score { net: 1, ..x }));
}
