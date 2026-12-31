//! Forward product of two machines. Explore both possible readings on every
//! admissible clock, synchronising the input bit even on different routes.
use super::*;
fn advance(q: Policy, s: usize, t: usize, bit: usize) -> usize {
    let idx = s >> 3;
    let mask = s & 3;
    if idx < 7 && q[idx] == t {
        ((2 * idx + 1 + bit).min(7) << 3) | (bit << 2) | mask
    } else if s & 4 != 0 {
        (idx << 3) | (bit << 2) | mask | (bit << (t % 2))
    } else {
        s
    }
}
fn explore(q: Policy, p: Policy, cyclic: bool, onset: usize) -> (usize, usize) {
    let mut current = vec![0];
    let mut seen = [0u8; 4096];
    let mut next = vec![];
    let mut calls = 0;
    for t in 0..64 {
        let live = t >= onset && (!cyclic || (t - onset) % 16 < 8);
        for &s in &current {
            for b in 0..=usize::from(live) {
                calls += 1;
                let r = 64 * advance(p, s / 64, t, b) + advance(q, s % 64, t, b);
                if seen[r] != t as u8 + 1 {
                    seen[r] = t as u8 + 1;
                    next.push(r)
                }
            }
        }
        std::mem::swap(&mut current, &mut next);
        next.clear();
    }
    let mut flags = 0;
    for s in current {
        let a = (s / 64) & 3;
        let b = s & 3;
        let events = [
            a != 0 && b == 0,
            a == 3 && b != 3,
            b != 0 && a == 0,
            b == 3 && a != 3,
            a & !b != 0,
            b & !a != 0,
        ];
        for (j, v) in events.into_iter().enumerate() {
            flags |= usize::from(v) << j
        }
    }
    (flags, calls)
}
pub fn run() -> R<()> {
    let qs: Vec<Policy> = serde_json::from_reader(io::stdin())?;
    let p = base();
    let mut flags = vec![];
    let mut work = 0;
    for cyclic in [false, true] {
        for onset in 12..=36 {
            for &q in &qs {
                assert!(legal(&q));
                let (f, c) = explore(q, p, cyclic, onset);
                flags.push(f);
                work += c;
            }
        }
    }
    println!("{}", json!({"flags":flags,"transitions":work}));
    Ok(())
}
#[test]
fn identical() {
    for i in [12, 28, 36] {
        assert_eq!(explore(base(), base(), true, i).0, 0)
    }
}
