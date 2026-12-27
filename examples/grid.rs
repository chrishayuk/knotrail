//! A tiny dependency grid and a reproducible CPU microbenchmark.
//! Usage: cargo run -p knotrail --example grid --all-features --release -- 10000
use knotrail::{cypher, journal::Journal, snapshot::*, visit, Pin};
use std::{env, fs, time::Instant};

fn publish(n: u64, parent: Pin, edited: bool) -> Vec<u8> {
    let link = |id| Edge {
        target: id,
        role: "FEEDS",
        origin: 1,
        weight: 0.5,
        port: 0,
    };
    let wires: Vec<_> = (1..=n)
        .map(|i| {
            let next = if i == 1 && edited { 3 } else { i % n + 1 };
            [link(next), link(i % n + 1)]
        })
        .collect();
    let rows: Vec<_> = (1..=n)
        .zip(&wires)
        .map(|(id, edges)| {
            (
                Node {
                    id,
                    label: "Switch",
                    origin: id,
                    value: 1,
                },
                edges.as_slice(),
            )
        })
        .collect();
    encode(&rows, parent, 256 << 20).unwrap()
}
fn signal(view: Snapshot<'_>) -> Vec<(u64, usize, u64)> {
    let mut outputs = vec![];
    visit(
        &[1],
        Some(0.5),
        |id| view.row(id),
        |u| u.edge.target,
        |_, u, v, score| {
            outputs.push((v.unwrap_or(u).edge.target, u.slot, score.to_bits()));
            Ok(())
        },
    )
    .unwrap();
    outputs
}
fn main() {
    let n = env::args()
        .nth(1)
        .map(|x| x.parse().unwrap())
        .unwrap_or(1024);
    assert!((4..=1_000_000).contains(&n));
    let dir = env::temp_dir().join(format!("graph-grid-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let file = dir.join("journal");
    let start = Instant::now();
    let base = publish(n, [0; 32], false);
    let encode = start.elapsed();
    let mut db = Journal::open(&file, 256 << 20).unwrap();
    let root = db.publish([0; 32], &base).unwrap();
    let t = Instant::now();
    let revised = publish(n, root, true);
    let tip = db.publish(root, &revised).unwrap();
    let update = t.elapsed();
    drop(db);
    let t = Instant::now();
    let mut db = Journal::open(&file, 256 << 20).unwrap();
    let bytes = db.read(tip).unwrap();
    let current = Snapshot::open(&bytes, tip, 256 << 20).unwrap();
    let restore = t.elapsed();
    assert_eq!(db.audit(tip, 2).unwrap(), 2);
    let old = db.read(root).unwrap();
    let original = Snapshot::open(&old, root, 256 << 20).unwrap();
    let a = signal(original);
    assert_eq!(a.len(), 6);
    let b = signal(current);
    assert_ne!(a[0], b[0]);
    assert_eq!(a[3..], b[3..]);
    let plan = cypher::parse("MATCH (s:Switch {id:1})-[:FEEDS]->(t) RETURN t.id").unwrap();
    assert_eq!(
        plan.inspect(current, 3).unwrap().result,
        knotrail::Projection::Ids(vec![3, 2])
    );
    let start = Instant::now();
    for _ in 0..10_000 {
        std::hint::black_box(signal(current));
    }
    let elapsed = start.elapsed();
    println!("nodes={n} edges={} snapshot={} database={} encode={encode:?} revise={update:?} reopen={restore:?} walks_10000={elapsed:?}",2*n,bytes.len(),file.metadata().unwrap().len());
    drop(db);
    fs::remove_dir_all(dir).unwrap();
}
