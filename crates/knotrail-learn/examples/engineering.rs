//! Local preview timings. Run with cargo run --release --example engineering.
use knotrail_learn::evidence::{independence, Acquisition, Definition, Independence};
use knotrail_learn::investigation::Index;
use std::collections::{BTreeMap, BTreeSet};
use std::hint::black_box;
use std::time::Instant;

// Warm once, then calibrate batch size so small operations clear the clock floor.
fn measure<T>(name: &str, f: impl Fn() -> T) {
    let batch = |n| {
        let start = Instant::now();
        for _ in 0..n {
            black_box(f());
        }
        start.elapsed().as_nanos() as u64
    };
    let once = batch(1).max(1);
    let n = (3_000_000 / once).clamp(1, 100_000);
    let mut samples: [u64; 11] = std::array::from_fn(|_| batch(n) / n);
    samples.sort_unstable();
    println!(
        "{name}  {}  {}  {}  {n}",
        samples[2], samples[5], samples[8]
    );
}

fn ancestry(n: u64) {
    let key = |node| Definition {
        revision: [1; 32],
        node,
    };
    let history: BTreeMap<_, _> = (1..=n)
        .map(|id| {
            let parents = [id - 1, id / 2]
                .into_iter()
                .filter(|&v| v != 0)
                .map(key)
                .collect();
            (
                key(id),
                Acquisition {
                    origins: BTreeSet::from([format!("origin-{id}")]),
                    parents,
                    complete: true,
                },
            )
        })
        .collect();
    let disjoint = BTreeSet::from(["held".into()]);
    let overlap = BTreeSet::from(["origin-1".into()]);
    let run = |groups| independence(black_box(&history), key(n), groups).unwrap();
    assert_eq!(run(&disjoint), Independence::DeclaredDisjoint);
    assert_eq!(run(&overlap), Independence::Overlap(overlap.clone()));
    measure(&format!("evidence/{n}/disjoint"), || run(&disjoint));
    measure(&format!("evidence/{n}/overlap"), || run(&overlap));
}

fn panel(n: usize, probes: usize, values: usize) {
    let rows: Vec<Vec<_>> = (0..n)
        .map(|i| {
            (0..probes)
                .map(|q| {
                    // Every column has the stated number of distinct outcomes.
                    ((i ^ (q * 37)) % values) as i64
                })
                .collect()
        })
        .collect();
    let prices = vec![Some(1); probes];
    let pin = knotrail::pin(&serde_json::to_vec(&(&rows, &prices)).unwrap());
    let build = || Index::new(pin, black_box(&rows), &prices).unwrap();
    let idx = build();
    let scan = || {
        idx.start(pin, &[], 1)
            .unwrap()
            .distinctions()
            .map(|d| d.pairs)
            .sum::<u64>()
    };
    assert_eq!(scan(), (n * (n - n / values) / 2 * probes) as u64);
    let observe = || {
        let mut r = idx.start(pin, &[], 1).unwrap();
        r.observe(pin, 0, rows[0][0]).unwrap();
        r.survivors().count()
    };
    assert_eq!(observe(), n / values);
    let prefix = format!("index/{n}x{probes}x{values}");
    measure(&format!("{prefix}/build_drop"), build);
    measure(&format!("{prefix}/scan"), scan);
    measure(&format!("{prefix}/observe_count"), observe);
}

fn main() {
    println!("operation  ns_p25  ns_median  ns_p75  batch");
    for n in [128, 4096] {
        ancestry(n);
    }
    for (n, p, v) in [(64, 16, 4), (512, 128, 8), (512, 128, 256), (4096, 64, 16)] {
        panel(n, p, v);
    }
}
