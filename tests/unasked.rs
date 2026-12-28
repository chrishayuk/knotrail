//! What a tick costs where most results were never asked for.
#![cfg(feature = "compute")]
#[cfg(feature = "sqlite")]
#[path = "saved/shelf.rs"]
mod shelf;

use knotrail::{
    compute::{Budget, Call, Evaluation, Operations, Options, Session},
    ordered2::{commit, Body, EdgeDecl, Edit, Graph, Outgoing, Store},
    pin, Id, Pin,
};
use std::sync::{
    atomic::{AtomicUsize, Ordering},
    Arc,
};

const OPTIONS: Options = Options {
    evaluation: Evaluation::OnDemand,
    ..Options::DEFAULT
};
const ASKED: Id = 1;

struct Observed;
impl Operations for Observed {
    type Value = u64;
    type Error = String;
    fn version(&self) -> Pin {
        [1; 32]
    }
    fn run(&self, call: Call<'_, u64>) -> Result<u64, String> {
        Ok(call.observed.copied().unwrap_or(0))
    }
    fn identity(&self, value: &u64) -> Pin {
        pin(&value.to_le_bytes())
    }
}
/// Results put in doubt by the third tick. Every tick observes one occurrence
/// that nothing reads, and asks for no other.
fn doubted(occurrences: u64) -> usize {
    let body = || Body::new("Observed", 1, &[]).unwrap();
    let edits: Vec<_> = (1..=occurrences)
        .map(|id| Edit::PutNode(id, body()))
        .collect();
    let mut store = Store::new();
    let first = commit(&store, &[], &edits).unwrap();
    let first = first.admit(&mut store).unwrap();
    let graph = Graph::open(&store, first).unwrap();
    let mut session = Session::new(Observed, &graph, OPTIONS).unwrap();
    let mut doubted = 0;
    for tick in 0..3 {
        session.observe(&graph, [(ASKED, tick)]).unwrap();
        doubted = session.spent().invalidated as usize;
        session.demand(&graph, tick, [ASKED]).unwrap();
        assert_eq!(session.value(tick, ASKED), Some(&tick));
    }
    doubted
}
#[test]
fn a_tick_costs_nothing_for_what_was_never_asked_for() {
    assert_eq!(doubted(1_000), doubted(10));
}

/// Reads its own result of one tick ago.
const BEFORE: &str = "BEFORE";

struct Counts;
impl Operations for Counts {
    type Value = u64;
    type Error = String;
    fn version(&self) -> Pin {
        [2; 32]
    }
    fn delay(&self, _: &Outgoing<'_>) -> u64 {
        1
    }
    fn run(&self, call: Call<'_, u64>) -> Result<u64, String> {
        let before = call.inputs.first().and_then(|input| input.value());
        Ok(before.map_or(0, |before| before + 1))
    }
    fn identity(&self, value: &u64) -> Pin {
        pin(&value.to_le_bytes())
    }
}
/// A graph in which every occurrence reads its own result of the tick before.
fn readers(occurrences: u64) -> (Store<'static>, Pin) {
    let body = |label| Body::new(label, 1, &[]).unwrap();
    let own = |id| EdgeDecl {
        id,
        target: id,
        port: 0,
        weight: 1.0,
        body: body(BEFORE),
    };
    let nodes = (1..=occurrences).map(|id| Edit::PutNode(id, body("Counts")));
    let rows = (1..=occurrences).map(|id| Edit::SetRow(id, vec![own(id)]));
    let edits: Vec<_> = nodes.chain(rows).collect();
    let mut store = Store::new();
    let first = commit(&store, &[], &edits).unwrap();
    let first = first.admit(&mut store).unwrap();
    (store, first)
}
/// Options on demand, and how often a session with them asked whether to stop.
fn counting() -> (Options, Arc<AtomicUsize>) {
    let asked = Arc::new(AtomicUsize::new(0));
    let count = asked.clone();
    let stop = move || {
        count.fetch_add(1, Ordering::Relaxed);
        false
    };
    let budget = Budget {
        stop: Some(Arc::new(stop)),
        ..Budget::UNLIMITED
    };
    (Options { budget, ..OPTIONS }, asked)
}
/// One more tick: how often the session asked whether to stop, and what the
/// tick put in doubt.
fn tick(session: &mut Session<Counts>, graph: &Graph<'_>, asked: &AtomicUsize) -> (usize, u64) {
    let before = asked.load(Ordering::Relaxed);
    session.observe(graph, []).unwrap();
    let steps = asked.load(Ordering::Relaxed) - before;
    (steps, session.spent().invalidated)
}
/// The sixth tick. One occurrence is asked for at every tick, or none is.
fn sixth(occurrences: u64, is_asked: bool) -> (usize, u64) {
    let (store, first) = readers(occurrences);
    let graph = Graph::open(&store, first).unwrap();
    let (options, asked) = counting();
    let mut session = Session::new(Counts, &graph, options).unwrap();
    let mut last = (0, 0);
    for now in 0..6 {
        last = tick(&mut session, &graph, &asked);
        if is_asked {
            session.demand(&graph, now, [ASKED]).unwrap();
            assert_eq!(session.value(now, ASKED), Some(&now));
        }
    }
    last
}
#[test]
fn a_tick_costs_nothing_for_readers_of_their_past_that_are_in_doubt() {
    assert_eq!(sixth(1_000, false), sixth(10, false));
    assert_eq!(sixth(1_000, true), sixth(10, true));
    // The one that was asked for is known at the last tick, so it is news.
    assert_eq!(sixth(10, true).1, 1);
    assert_eq!(sixth(10, false).1, 0);
}
#[cfg(feature = "sqlite")]
mod resumed {
    use super::*;
    use crate::shelf::Shelf;
    use knotrail::compute::Codec;

    const SAVED: &str = "readers";
    const ROOM: u64 = 1 << 20;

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
    /// The first tick after three ticks were saved and taken up again.
    fn first(occurrences: u64) -> (usize, u64) {
        let (store, first) = readers(occurrences);
        let graph = Graph::open(&store, first).unwrap();
        let mut session = Session::new(Counts, &graph, OPTIONS).unwrap();
        for _ in 0..3 {
            session.observe(&graph, []).unwrap();
        }
        let name = format!("knotrail-unasked-{}-{occurrences}", std::process::id());
        let file = std::env::temp_dir().join(name);
        let archive = Shelf::open(&file, Bytes, ROOM);
        archive.save(SAVED, &store, &mut session).unwrap();
        let (options, asked) = counting();
        let resumed = archive.resume(SAVED, Counts, &store, options);
        let mut resumed = resumed.unwrap().unwrap();
        let spent = tick(&mut resumed, &graph, &asked);
        drop((resumed, archive));
        for end in ["", "-wal", "-shm"] {
            let mut path = file.clone().into_os_string();
            path.push(end);
            _ = std::fs::remove_file(path);
        }
        spent
    }
    #[test]
    fn a_tick_after_resuming_costs_nothing_for_them_either() {
        assert_eq!(first(1_000), first(10));
    }
}
