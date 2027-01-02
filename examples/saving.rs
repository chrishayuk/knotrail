//! How long it takes to save a session after one more tick.
//!
//! cargo run --release --example saving --features compute,sqlite -- 10000 1000
//!
//! A third number bounds the bytes of results in the file, with all that is
//! written about each.
#[allow(dead_code)]
mod support;

use knotrail::{
    compute::{Call, Codec, Dependence, Operations, Options, Session, Sessions},
    ordered2::{
        commit, Body, Durability, EdgeDecl, Edit, Graph, Occurrence, Outgoing, Repository, Store,
    },
    pin, Pin,
};
use std::{env, fs, path::Path, process, time::Instant};
use support::{finish, percentiles, Outcome};

const TOTAL: &str = "Total";
const YESTERDAY: &str = "YESTERDAY";
const SAVED: &str = "totals";
const SAVES: u64 = 50;
const CACHE: u64 = 1 << 30;
const LIMITS: Options = Options {
    operations: 100_000_000,
    workers: 1,
    remembered: 0,
    ..Options::DEFAULT
};

/// Each occurrence adds what arrives to its own total of yesterday.
struct Totals;
impl Operations for Totals {
    type Value = u64;
    type Error = ();
    fn version(&self) -> Pin {
        [1; 32]
    }
    fn delay(&self, edge: &Outgoing<'_>) -> u64 {
        (edge.record.label == YESTERDAY).into()
    }
    /// Without news a total stays what it was, with the same cause.
    fn dependence(&self, _: &Outgoing<'_>, _: &Occurrence<'_>) -> Dependence {
        Dependence::Value
    }
    fn run(&self, call: Call<'_, u64>) -> Result<u64, ()> {
        let before = call.inputs.iter().filter_map(|i| i.value()).sum::<u64>();
        Ok(before + call.observed.copied().unwrap_or(0))
    }
    fn identity(&self, value: &u64) -> Pin {
        pin(&value.to_le_bytes())
    }
}
struct Bytes;
impl Codec for Bytes {
    type Value = u64;
    fn version(&self) -> Pin {
        pin(b"u64, little endian")
    }
    fn encode(&self, value: &u64) -> Vec<u8> {
        value.to_le_bytes().to_vec()
    }
    fn decode(&self, bytes: &[u8]) -> Option<u64> {
        Some(u64::from_le_bytes(bytes.try_into().ok()?))
    }
}
fn run(dir: &Path, occurrences: u64, ticks: u64, cache: u64) -> Outcome<()> {
    let mut edits = vec![];
    for id in 1..=occurrences {
        let yesterday = EdgeDecl {
            id,
            target: id,
            port: 0,
            weight: 1.0,
            body: Body::new(YESTERDAY, 1, &[])?,
        };
        let body = Body::new(TOTAL, 1, &[])?;
        edits.extend([Edit::PutNode(id, body), Edit::SetRow(id, vec![yesterday])]);
    }
    let mut store = Store::new();
    let mut repo = Repository::create(&dir.join("graph"), Durability::Device)?;
    let first = commit(&store, &[], &edits)?;
    repo.publish("main", &first, &[])?;
    let tip = first.admit(&mut store)?;
    let graph = Graph::open(&store, tip)?;
    let mut session = Session::new(Totals, &graph, LIMITS)?;
    for tick in 0..ticks {
        session.observe(&graph, [(tick % occurrences + 1, 1)])?;
    }
    let sessions = Sessions::of(&mut repo, Bytes, cache)?;
    let start = Instant::now();
    sessions.save(&mut repo, SAVED, &mut session)?;
    println!("first_save_ms={:.1}", start.elapsed().as_secs_f64() * 1e3);
    let mut millis = vec![];
    for tick in 0..SAVES {
        session.observe(&graph, [(tick % occurrences + 1, 1)])?;
        let start = Instant::now();
        sessions.save(&mut repo, SAVED, &mut session)?;
        millis.push(start.elapsed().as_secs_f64() * 1e3);
    }
    percentiles("later_save", millis);
    println!("results_written_by_the_last={}", sessions.written().results);
    Ok(())
}
fn main() {
    let mut sizes = env::args().skip(1).map(|n| n.parse::<u64>());
    let mut size = |default| sizes.next().unwrap_or(Ok(default));
    let dir = env::temp_dir().join(format!("knotrail-saving-{}", process::id()));
    finish((|| {
        let (occurrences, ticks, cache) = (size(10_000)?, size(1_000)?, size(CACHE)?);
        fs::create_dir(&dir)?;
        let outcome = run(&dir, occurrences, ticks, cache);
        fs::remove_dir_all(&dir)?;
        outcome
    })());
}
