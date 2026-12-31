//! Post hoc paired diagnostics on original panels. Never feeds discovery.
#[allow(dead_code)]
#[path = "../../../invent-control/src/simulator.rs"]
mod simulator;
use learn_invent_control::*;
use serde_json::{json, Value};
use std::io::{self, BufRead};
fn used(t: &simulator::Tape, q: Policy) -> (u64, i64) {
    let r = t.play(q, 3, true);
    let mut i = 0;
    let mut paid = 0u64;
    for _ in 0..3 {
        paid |= 1 << q[i];
        i = i * 2 + 1 + t.check(q[i]) as usize;
    }
    let mut lessons = 0u64;
    for (k, &seen) in r.seen.iter().enumerate() {
        if seen && paid & (1 << k) == 0 && t.check(k) > 0 {
            lessons |= 1 << k
        }
    }
    assert_eq!(lessons.count_ones() as i64, r.score.lessons);
    assert_eq!(child(lessons), r.score.acquired == 1);
    (lessons, r.score.uses)
}
fn child(m: u64) -> bool {
    let even = 0x5555555555555555;
    m & even != 0 && m & !even != 0
}
fn main() -> R<()> {
    let a: Vec<_> = std::env::args().collect();
    let report: Value = serde_json::from_reader(std::fs::File::open(&a[1])?)?;
    let original: Value =
        serde_json::from_str(include_str!("../../../invent-control/original.json"))?;
    let p: Policy = serde_json::from_value(original["policy"].clone())?;
    let q: Policy = serde_json::from_value(report["beneficial"][0]["q"].clone())?;
    let mut total = 0;
    let mut both = 0;
    let mut different = 0;
    let mut cuts = [0; 2];
    let mut budget = [0; 2];
    let mut examples = [None, None];
    for line in io::stdin().lock().lines() {
        let banks: [Vec<u64>; 3] = serde_json::from_str(&line?)?;
        for b in &banks[..2] {
            for &bits in b {
                total += 1;
                let t: simulator::Tape = serde_json::from_value(json!((0..64)
                    .map(|k| (bits >> k) & 1)
                    .collect::<Vec<_>>()))?;
                let (x, u) = used(&t, p);
                let (y, v) = used(&t, q);
                if !(child(x) && child(y)) {
                    continue;
                }
                both += 1;
                different += usize::from(x != y);
                let mut any = [false; 2];
                for k in 0..64 {
                    let after = [child(x & !(1 << k)), child(y & !(1 << k))];
                    if after[0] != after[1] {
                        any[usize::from(after[1])] = true;
                        if after[0] && examples[0].is_none() {
                            examples[0] = Some(
                                json!({"bits":bits,"withdraw":k,"old_lessons":x,"new_lessons":y}),
                            )
                        }
                    }
                }
                for i in 0..2 {
                    cuts[i] += usize::from(any[i])
                }
                // Sibling needs one free use from an eight-use pool after serving the root.
                if (u < 8) != (v < 8) {
                    budget[usize::from(v < 8)] += 1;
                    if u < 8 && examples[1].is_none() {
                        examples[1] = Some(json!({"bits":bits,"old_uses":u,"new_uses":v}))
                    }
                }
            }
        }
    }
    println!(
        "{}",
        json!({"q":q,"total":total,"both":both,"sources_differ":different,"withdrawal_loss_gain":cuts,"sibling_loss_gain":budget,"examples":examples})
    );
    Ok(())
}
