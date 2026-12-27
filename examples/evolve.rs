//! Cost of small durable revisions under `ordered1` and experimental `ordered2`.
//! Usage: cargo run --release --all-features --example evolve -- 100000
mod support;

use knotrail::{journal::Journal, ordered2::*, snapshot, snapshot::Snapshot, visit};
use std::{env, fs, hint::black_box, path::Path, process, time::Instant};
use support::*;

const LIMIT: usize = 1 << 30;
const FANOUT: u64 = 2;
const REVISIONS: u64 = 20;
const WALKS: u64 = 10_000;
const BRANCH: &str = "main";

fn graph(n: u64) -> Result<Vec<u8>, snapshot::Error> {
    let link = |i| snapshot::Edge {
        target: scatter(i, n),
        role: "FEEDS",
        origin: 1,
        weight: 0.5,
        port: 0,
    };
    let node = |id| snapshot::Node {
        id,
        label: "Switch",
        origin: id,
        value: 1,
    };
    let wires: Vec<[_; FANOUT as usize]> = (0..n)
        .map(|i| [link(FANOUT * i), link(FANOUT * i + 1)])
        .collect();
    let rows: Vec<_> = (1..=n)
        .map(node)
        .zip(wires.iter().map(|w| &w[..]))
        .collect();
    snapshot::encode(&rows, [0; 32], LIMIT)
}
fn ordered1(file: &Path, base: &[u8], n: u64) -> Outcome<()> {
    let mut journal = Journal::open(file, LIMIT)?;
    let mut root = journal.publish([0; 32], base)?;
    let size = file.metadata()?.len();
    // Every revision writes a complete snapshot, so a few are enough.
    let revisions = 3;
    let mut bytes = base.to_vec();
    let start = Instant::now();
    for i in 0..revisions {
        let view = Snapshot::open(&bytes, root, LIMIT)?;
        let next = view.repoint(scatter(i, n), 0, scatter(i + n, n), LIMIT)?;
        root = journal.publish(root, &next)?;
        bytes = next;
    }
    report("ordered1 revise", start, revisions);
    let grown = file.metadata()?.len() - size;
    println!("ordered1 revision_bytes={}", grown / revisions);
    drop(journal);
    let start = Instant::now();
    let bytes = Journal::open(file, LIMIT)?.read(root)?;
    let view = Snapshot::open(&bytes, root, LIMIT)?;
    report("ordered1 reopen", start, 1);
    let start = Instant::now();
    for i in 0..WALKS {
        visit(
            &[scatter(i, n)],
            Some(0.5),
            |id| view.row(id),
            |u| u.edge.target,
            |_, _, _, w| {
                black_box(w);
                Ok(())
            },
        )?;
    }
    report("ordered1 scattered_walks_10000", start, 1);
    Ok(())
}
fn walks(profile: &str, store: &Store<'_>, tip: snapshot::Pin, n: u64) -> Outcome<()> {
    let start = Instant::now();
    let g = Graph::open(store, tip)?.rows()?;
    report(&format!("{profile} open_rows"), start, 1);
    let start = Instant::now();
    for i in 0..WALKS {
        visit(
            &[scatter(i, n)],
            Some(0.5),
            |id| g.row(id),
            |u| u.target,
            |_, _, _, w| {
                black_box(w);
                Ok(())
            },
        )?;
    }
    report(&format!("{profile} scattered_walks_10000"), start, 1);
    Ok(())
}
fn ordered2(file: &Path, base: &[u8], n: u64) -> Outcome<()> {
    let mut repository = Repository::create(file, Durability::Device)?;
    let mut store = Store::new();
    let source = Snapshot::identify(base, LIMIT)?;
    let start = Instant::now();
    let first = import(&store, source)?;
    report("ordered2 import", start, 1);
    println!("ordered2 import_bytes={}", first.segment().bytes().len());
    let mut tip = repository.publish(BRANCH, &first, &[])?;
    first.admit(&mut store)?;
    let mut written = 0;
    let start = Instant::now();
    for i in 0..REVISIONS {
        // The same edits as the other profile. Import numbers edges by slot.
        let id = FANOUT * (scatter(i, n) - 1) + 1;
        let mut edge = Graph::open(&store, tip)
            .and_then(|g| g.edge(id))?
            .declaration();
        edge.target = scatter(i + n, n);
        let next = commit(&store, &[tip], &[Edit::ReplaceEdge(edge)])?;
        written += next.segment().bytes().len() as u64;
        tip = repository.publish(BRANCH, &next, &[])?;
        next.admit(&mut store)?;
    }
    report("ordered2 revise", start, REVISIONS);
    println!("ordered2 revision_bytes={}", written / REVISIONS);
    walks("ordered2 admitted", &store, tip, n)?;
    let start = Instant::now();
    audit(&store, tip)?;
    report("ordered2 audit", start, 1);
    drop(repository);
    for (name, verify) in [("full", Verify::Now), ("lazy", Verify::OnRead)] {
        let start = Instant::now();
        let store = Repository::open(file, Durability::Device)?.load(verify)?;
        Graph::open(&store, tip).and_then(|g| g.row(1).map(|_| ()))?;
        report(&format!("ordered2 reopen_{name}"), start, 1);
        if verify == Verify::OnRead {
            walks("ordered2 lazy", &store, tip, n)?;
        }
    }
    let start = Instant::now();
    let packed = compact(&store, &[tip], usize::MAX)?;
    report("ordered2 compact", start, 1);
    println!("ordered2 compact_bytes={}", packed.bytes().len());
    Ok(())
}
fn run() -> Outcome<()> {
    let n = env::args().nth(1).map_or(Ok(10_000), |x| x.parse())?;
    let dir = env::temp_dir().join(format!("knotrail-evolve-{}", process::id()));
    fs::create_dir(&dir)?;
    let base = graph(n)?;
    println!("nodes={n} ordered1 snapshot_bytes={}", base.len());
    let outcome = ordered1(&dir.join("ordered1"), &base, n)
        .and_then(|()| ordered2(&dir.join("ordered2"), &base, n));
    fs::remove_dir_all(dir)?;
    outcome
}
fn main() {
    finish(run());
}
