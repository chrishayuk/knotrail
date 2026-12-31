//! BENCH-037–044. Standalone research, intentionally outside either library.
#[path = "vocabulary/search.rs"]
mod search;
#[path = "vocabulary/world.rs"]
mod world;
use search::Memory;
use serde::Serialize;
use std::{hint::black_box, time::Instant};

const GROUPS: usize = 5;
const RADIX: usize = 64;
type Probe = [u64; 3];
type Triple = [u8; 3];
const OPEN: Probe = [u64::MAX; 3];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Family {
    Stable,
    Drift,
    Independent,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Policy {
    Fresh,
    Joint,
    Separate,
    Shuffled,
    Passive,
    Fixed,
    Trust,
    Withhold(usize),
    Alternate(usize),
    Prefix(usize),
    Bounded(usize),
}
const FAMILIES: [Family; 3] = [Family::Stable, Family::Drift, Family::Independent];
fn policies() -> Vec<Policy> {
    use Policy::*;
    let mut p = vec![
        Fresh,
        Joint,
        Separate,
        Shuffled,
        Passive,
        Fixed,
        Trust,
        Withhold(10),
        Alternate(10),
        Withhold(1),
        Alternate(1),
    ];
    p.extend([0, 2, 4, 6].map(Prefix));
    p.extend([4, 16, 64, 128, 256, 320].map(Bounded));
    p
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
struct Counts {
    labels: u64,
    lookups: u64,
    offered: u64,
    checks: u64,
    rejected: u64,
    writes: u64,
    replaced: u64,
    closed: u64,
    recomposed: u64,
    exact: u64,
    by_block: [u64; 10],
    by_depth: [u64; 4],
    correct_by_block: [u64; 10],
}

#[derive(Debug, Serialize, PartialEq)]
struct Record {
    family: String,
    policy: String,
    bytes: usize,
    seed: u64,
    #[serde(flatten)]
    counts: Counts,
}

fn run<const DENSE: bool, const BATCH: bool>(
    seed: u64,
    family: Family,
    policy: Policy,
    timed: bool,
) -> (Record, u128) {
    let targets = world::tasks(seed, family);
    let mut counts = Counts::default();
    let mut outputs = Vec::with_capacity(targets.len());
    let start = timed.then(Instant::now);
    let mut memory = Memory::new(policy);
    let battery = BATCH.then(|| world::Battery::compile(std::hint::black_box(&search::SPLIT)));
    let bytes = memory.bytes();
    for (stage, target) in targets.iter().enumerate() {
        let before = counts.labels;
        let candidate = if let Some(q) = &battery {
            memory.packed(
                target.depth,
                |g| q.ask::<0, 3>(target, g),
                |g| q.ask::<0, 1>(target, g)[0],
                |g| q.ask::<1, 2>(target, g),
                |g, offer| target.ask::<false>(g, offer),
                &mut counts,
            )
        } else {
            memory.discover(
                stage + 1,
                target.depth,
                |g, offer| target.ask::<DENSE>(g, offer),
                &mut counts,
            )
        };
        outputs.push(candidate);
        let spent = counts.labels - before;
        counts.by_block[stage / 100] += spent;
        counts.by_depth[target.depth - 2] += spent;
    }
    drop(black_box(memory));
    let nanos = start.map_or(0, |now| now.elapsed().as_nanos());
    for (stage, (target, solution)) in targets.iter().zip(outputs).enumerate() {
        if target.qualify(&solution) {
            counts.exact += 1;
            counts.correct_by_block[stage / 100] += 1;
        } else {
            assert_eq!(policy, Policy::Trust);
        }
    }
    (
        Record {
            seed,
            family: format!("{family:?}"),
            policy: format!("{policy:?}"),
            bytes,
            counts,
        },
        nanos,
    )
}

fn main() {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let first = match args[0].as_str() {
        "dev" => 113,
        "confirm" => 129,
        _ => panic!("expected dev or confirm"),
    };
    if args.len() == 1 {
        let mut rows = Vec::new();
        for family in FAMILIES {
            for policy in policies() {
                for seed in first..first + 16 {
                    let row = run::<false, false>(seed, family, policy, false).0;
                    assert_eq!(row, run::<true, false>(seed, family, policy, false).0);
                    if matches!(policy, Policy::Fresh | Policy::Joint) {
                        assert_eq!(row, run::<false, true>(seed, family, policy, false).0);
                    }
                    rows.push(row);
                }
            }
        }
        println!("{}", serde_json::to_string(&rows).unwrap());
        return;
    }
    assert_eq!(args.len(), 5);
    let family = FAMILIES
        .into_iter()
        .find(|p| format!("{p:?}") == args[1])
        .unwrap();
    let policy = policies()
        .into_iter()
        .find(|p| format!("{p:?}") == args[2])
        .unwrap();
    let repeat = args[4].parse::<u64>().unwrap();
    let (mut elapsed, mut labels, mut exact) = (0, 0, 0);
    for _ in 0..repeat {
        for seed in first..first + 16 {
            let (row, nanos) = match args[3].as_str() {
                "dense" => run::<true, false>(seed, family, policy, true),
                "batch" => run::<false, true>(seed, family, policy, true),
                "sparse" => run::<false, false>(seed, family, policy, true),
                _ => panic!("unknown interface"),
            };
            elapsed += nanos;
            labels += row.counts.labels;
            exact += row.counts.exact;
        }
    }
    println!(
        "{}",
        serde_json::json!({"acquire_ns":elapsed,"labels":labels,"exact":exact})
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use Policy::*;

    #[test]
    fn exact_splits_for_every_attribute_and_both_teachers() {
        for x in 0..64 {
            let mut work = Counts::default();
            let t = [x, 63 - x, (x + 5) % 64];
            let acquired = Memory::new(Fresh).discover(
                1,
                5,
                |_, q| (0..3).all(|i| q[i] & (1 << t[i]) != 0),
                &mut work,
            );
            assert_eq!(acquired, [t; 5]);
            assert_eq!(work.labels, 90);
        }
        for p in policies() {
            let one = run::<false, false>(1, Family::Drift, p, false).0;
            assert_eq!(one, run::<true, false>(1, Family::Drift, p, false).0);
        }
    }

    #[test]
    fn independent_recovery_and_withdrawal() {
        let study = |p| run::<false, false>(2, Family::Stable, p, false).0.counts;
        let joint = study(Joint);
        assert_eq!(joint.rejected, 0);
        assert_eq!(joint.labels, 63000 - 11 * joint.offered);
        assert_eq!(joint, study(Prefix(6)));
        assert_eq!(joint, study(Bounded(320)));
        for p in [Fresh, Passive, Withhold(1)] {
            assert_eq!(study(p).labels, 63000);
        }
        let alt = study(Alternate(1));
        assert_eq!(alt.labels, joint.labels);
        assert_eq!(alt.recomposed, joint.offered);
        assert_eq!(alt.closed, 3500);
        assert_eq!(alt.writes, 10500);
    }

    #[test]
    fn stale_fragments_are_never_silently_accepted() {
        let study = |p| run::<false, false>(3, Family::Drift, p, false).0.counts;
        assert!(study(Trust).exact < 1000);
        let verified = study(Joint);
        assert!(verified.rejected > 0);
        assert_eq!(verified.exact, 1000);
        assert_eq!(
            verified.labels,
            63000 + verified.offered - 12 * (verified.offered - verified.rejected)
        );
    }
}

#[cfg(test)]
mod balance {
    use super::*;
    #[test]
    fn equal_withdrawal_counts_at_each_depth() {
        let mut labels = [0u64; 3];
        for seed in 129..145 {
            let targets = world::tasks(seed, Family::Stable);
            let mut closed = [0; 4];
            let mut memory =
                [Policy::Joint, Policy::Withhold(2), Policy::Alternate(2)].map(Memory::new);
            let mut counts: [Counts; 3] = std::array::from_fn(|_| Counts::default());
            for (i, target) in targets.iter().enumerate() {
                // 2 closes access. 1 leaves it open. No other use of the stage counter.
                let close = i % 40 >= 36;
                closed[target.depth - 2] += usize::from(close);
                for (m, work) in memory.iter_mut().zip(&mut counts) {
                    let acquired = m.discover(
                        1 + usize::from(close),
                        target.depth,
                        |g, probe| target.ask::<false>(g, probe),
                        work,
                    );
                    assert!(target.qualify(&acquired));
                }
            }
            assert_eq!(closed, [25; 4]);
            assert_eq!(counts[1].closed, 350);
            assert_eq!(counts[2].closed, 350);
            assert_eq!(counts[0].labels, counts[2].labels);
            assert_eq!(
                counts[1].labels,
                counts[0].labels + 11 * counts[2].recomposed
            );
            for (sum, work) in labels.iter_mut().zip(counts) {
                *sum += work.labels;
            }
        }
        assert_eq!(labels, [448078, 505256, 448078]);
    }
}
