//! A graph file larger than memory: opened, read, edited, and recovered after a
//! process was killed. Run `build` where there is enough memory and the rest
//! where there is not.
//!
//! cargo run --release --all-features --example outgrown -- build FILE 100000000
//! cargo run --release --all-features --example outgrown -- read FILE
//! cargo run --release --all-features --example outgrown -- edit FILE 1000
//! cargo run --release --all-features --example outgrown -- check FILE COMMIT
//! cargo run --release --all-features --example outgrown -- audit FILE
mod support;
#[path = "support/synthetic.rs"]
mod synthetic;

use knotrail::{ordered2::*, snapshot::Pin};
use std::{collections::BTreeMap, env, fs, hint::black_box, path::Path, time::Instant};
use support::*;
use synthetic::*;

const ROWS: u64 = 1_000_000;
const COLD_ROWS: u64 = 1_000;
/// Every edit moves the weight of the first use of a node by this.
const STEP: f64 = 1.0;
const WEIGHT: f64 = 0.5;

/// A line of this process's status or of the machine's memory, on Linux.
fn kernel(file: &str, name: &str) -> Option<u64> {
    let text = fs::read_to_string(file).ok()?;
    let line = text.lines().find(|line| line.starts_with(name))?;
    let kilobytes = line.split_whitespace().nth(1)?.parse::<u64>().ok()?;
    Some(kilobytes * 1024)
}
fn memory(stage: &str) {
    let own = |name| kernel("/proc/self/status", name).unwrap_or(0) >> 20;
    println!(
        "{stage}: heap_mb={} mapped_mb={} peak_mb={}",
        own("RssAnon"),
        own("RssFile"),
        own("VmHWM")
    );
}
/// The node that an edit changes.
fn edited(edit: u64, n: u64) -> u64 {
    scatter(edit, n)
}
/// How often each node was edited.
fn edited_times(edits: u64, n: u64) -> BTreeMap<u64, u32> {
    let mut times = BTreeMap::new();
    (0..edits).for_each(|edit| *times.entry(edited(edit, n)).or_default() += 1);
    times
}
/// How many edits lead to a commit.
fn edits(store: &Store, tip: Pin) -> Outcome<u64> {
    let (mut count, mut at) = (0, tip);
    while let Some(parent) = Graph::open(store, at)?.parents()?.first() {
        (count, at) = (count + 1, *parent);
    }
    Ok(count)
}
fn verify_row(graph: &Graph, id: u64, n: u64, edits: &BTreeMap<u64, u32>) -> Outcome<()> {
    let row = graph.row(id)?;
    let read: Vec<u64> = row.uses().iter().map(|u| u.target).collect();
    assert_eq!(read, targets(id, n));
    let times = edits.get(&id).copied().unwrap_or(0);
    assert_eq!(row.uses()[0].weight, WEIGHT + STEP * f64::from(times));
    assert_eq!(row.uses()[1].weight, WEIGHT);
    Ok(())
}
fn build(file: &Path, n: u64) -> Outcome<()> {
    let mut repository = Repository::create(file, Durability::Device)?;
    let empty = Store::new();
    let first = load(&empty, [1; 32], synthetic(n))?;
    println!("pack_bytes={}", first.segment().bytes().len());
    repository.publish_packed(MAIN, &first, &[])?;
    Ok(())
}
fn read(file: &Path) -> Outcome<()> {
    let repository = Repository::open(file, Durability::Device)?;
    let size: u64 = repository
        .packs()?
        .iter()
        .map(|p| fs::metadata(&p.path).map_or(0, |m| m.len()))
        .sum();
    let total = kernel("/proc/meminfo", "MemTotal").unwrap_or(0);
    println!("file_mb={} memory_mb={}", size >> 20, total >> 20);
    let tip = repository.head(MAIN)?.ok_or("no head")?;
    let start = Instant::now();
    let store = repository.load_mapped(map)?;
    let graph = Graph::open(&store, tip)?;
    let (n, uses) = graph.counts()?;
    report("open", start, 1);
    println!("nodes={n} uses={uses}");
    memory("opened");
    let done = edited_times(edits(&store, tip)?, n);

    let mut times = vec![];
    for i in 0..COLD_ROWS {
        let start = Instant::now();
        black_box(graph.row(scatter(i, n))?);
        times.push(start.elapsed().as_secs_f64() * 1e3);
    }
    percentiles("row", times);
    let start = Instant::now();
    for i in 0..ROWS {
        verify_row(&graph, scatter(i, n), n, &done)?;
    }
    report("verified_row", start, ROWS);
    memory("after rows");
    let rows = graph.rows()?;
    for round in ["first", "second"] {
        let start = Instant::now();
        for i in 0..ROWS {
            for next in rows.row(scatter(i, n))?.uses() {
                black_box(rows.row(next.target)?);
            }
        }
        report(&format!("walk round={round}"), start, ROWS);
        memory("after walks");
    }
    Ok(())
}
/// Each published commit is printed, so whoever stops this knows the last one.
fn edit(file: &Path, count: u64) -> Outcome<()> {
    let mut repository = Repository::open(file, Durability::Device)?;
    let mut store = repository.load_mapped(map)?;
    let mut tip = repository.head(MAIN)?.ok_or("no head")?;
    let (n, _) = Graph::open(&store, tip)?.counts()?;
    let first = edits(&store, tip)?;
    let mut times = vec![];
    for i in first..first + count {
        let start = Instant::now();
        let graph = Graph::open(&store, tip)?;
        let mut edge = graph.row(edited(i, n))?.uses()[0].declaration();
        edge.weight += STEP;
        let next = commit(&store, &[tip], &[Edit::ReplaceEdge(edge)])?;
        tip = repository.publish(MAIN, &next, &[])?;
        times.push(start.elapsed().as_secs_f64() * 1e3);
        println!("published {} {}", i + 1, short(tip));
        next.admit(&mut store)?;
    }
    percentiles("edit", times);
    memory("after edits");
    Ok(())
}
/// After a kill: the last commit that was reported is there, or the one that
/// was being published, and every edit up to it is in the graph.
fn check(file: &Path, reported: &str) -> Outcome<()> {
    let repository = Repository::open(file, Durability::Device)?;
    let start = Instant::now();
    let store = repository.load_mapped(map)?;
    let tip = repository.head(MAIN)?.ok_or("no head")?;
    let graph = Graph::open(&store, tip)?;
    report("reopen", start, 1);
    let parent = graph.parents()?.first().copied();
    let is_there = short(tip) == reported || parent.map(short).as_deref() == Some(reported);
    assert!(is_there, "{} is neither", reported);
    let (n, uses) = graph.counts()?;
    assert_eq!(uses, 2 * n);
    let done = edited_times(edits(&store, tip)?, n);
    for id in done.keys() {
        verify_row(&graph, *id, n, &done)?;
    }
    let edits: u32 = done.values().sum();
    println!("edits={edits} head={}", short(tip));
    Ok(())
}
fn verify_all(file: &Path) -> Outcome<()> {
    let repository = Repository::open(file, Durability::Device)?;
    let store = repository.load_mapped(map)?;
    let tip = repository.head(MAIN)?.ok_or("no head")?;
    let start = Instant::now();
    audit(&store, tip)?;
    report("audit", start, 1);
    memory("after audit");
    Ok(())
}
fn run() -> Outcome<()> {
    let args: Vec<String> = env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    match args[..] {
        ["build", file, nodes] => build(Path::new(file), nodes.parse()?),
        ["read", file] => read(Path::new(file)),
        ["edit", file, count] => edit(Path::new(file), count.parse()?),
        ["check", file, reported] => check(Path::new(file), reported),
        ["audit", file] => verify_all(Path::new(file)),
        _ => Err("usage: outgrown build|read|edit|check|audit FILE [NODES|COUNT|COMMIT]".into()),
    }
}
fn main() {
    finish(run());
}
