#![cfg(all(feature = "compute", feature = "sqlite"))]
//! **What a correction far back reads of the graphs does not stay in memory until it ends.**
//! Every tick has a graph of its own here. With the three limits the call may take a fixed
//! number of bytes for each tick that it reaches, and not the pages of its graph.
//!
//! SQLite asks for its memory itself, so that is not counted here.
#[path = "saved/scratch.rs"]
mod scratch;

use knotrail::{compute::*, ordered2::*, pin, Id, Pin};
use scratch::Scratch;
use std::{
    alloc::{GlobalAlloc, Layout, System},
    cell::Cell,
    sync::Arc,
};

/// Counts for each thread, as tests run side by side.
struct Counting;
thread_local! {
    static LIVE: Cell<isize> = const { Cell::new(0) };
    static PEAK: Cell<isize> = const { Cell::new(0) };
}
fn count(by: isize) {
    // A thread that ends has nothing to count any more.
    _ = LIVE.try_with(|live| {
        live.set(live.get() + by);
        _ = PEAK.try_with(|peak| peak.set(peak.get().max(live.get())));
    });
}
// SAFETY: every call is passed on to the system's allocator unchanged.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        count(layout.size() as isize);
        System.alloc(layout)
    }
    unsafe fn dealloc(&self, pointer: *mut u8, layout: Layout) {
        count(-(layout.size() as isize));
        System.dealloc(pointer, layout);
    }
}
#[global_allocator]
static ALLOCATOR: Counting = Counting;

const NAME: &str = "run";
const CELL: &str = "Cell";
const TOTAL: &str = "Total";
const LEARN: &str = "Learn";
const READS: &str = "READS";
const BEFORE: &str = "BEFORE";
const CELLS: Id = 64;
const TOTAL_ID: Id = CELLS + 1;
const LEARNER: Id = CELLS + 2;
const SAVE_EVERY: u64 = 10;
/// More than all results take, so that no save drops one.
const ROOM: u64 = 1 << 32;
const GRAPH: usize = 64_000;
const HELD: u64 = 5;
const FEW: u64 = 200;
const MANY: u64 = 800;
/// Bytes for each tick more. The pages of its graph alone are 27,000.
const EACH_TICK: isize = 300;

/// Adds what it reads to what was observed. The total goes on from tick to tick.
struct Rules;
impl Operations for Rules {
    type Value = f64;
    type Error = ();
    fn version(&self) -> Pin {
        [1; 32]
    }
    fn identity(&self, value: &f64) -> Pin {
        pin(&value.to_bits().to_le_bytes())
    }
    fn delay(&self, edge: &Outgoing<'_>) -> u64 {
        (edge.record.label == BEFORE).into()
    }
    fn run(&self, call: Call<'_, f64>) -> Result<f64, ()> {
        let read = call.inputs.iter().filter_map(|input| input.value());
        Ok(call.observed.copied().unwrap_or(0.0) + read.sum::<f64>())
    }
}
impl Evolve for Rules {
    fn is_editor(&self, node: &Occurrence<'_>) -> bool {
        node.record.label == LEARN
    }
    /// Declares one cell anew, so every tick has a graph of its own.
    fn edits(&self, _: &Occurrence<'_>, value: &f64) -> Vec<Edit> {
        let tick = *value as u64;
        vec![Edit::PutNode(1 + tick % CELLS, body(CELL, tick + 1))]
    }
}
struct Bits;
impl Codec for Bits {
    type Value = f64;
    fn version(&self) -> Pin {
        [2; 32]
    }
    fn encode(&self, value: &f64) -> Vec<u8> {
        value.to_bits().to_le_bytes().to_vec()
    }
    fn decode(&self, bytes: &[u8]) -> Option<f64> {
        Some(f64::from_bits(u64::from_le_bytes(bytes.try_into().ok()?)))
    }
}
fn body(label: &str, count: u64) -> Body {
    Body::new(label, 1, &[("count", Value::Uint(count))]).unwrap()
}
fn graph() -> Vec<Edit> {
    let cells = (1..=CELLS).map(|id| (id, CELL));
    let nodes = cells.chain([(TOTAL_ID, TOTAL), (LEARNER, LEARN)]);
    let mut edits = Vec::from_iter(nodes.map(|(id, label)| Edit::PutNode(id, body(label, 0))));
    let reads = (1..=CELLS).map(|id| (id, READS));
    let row = reads
        .chain([(TOTAL_ID, BEFORE)])
        .map(|(target, label)| EdgeDecl {
            id: target,
            target,
            port: 0,
            weight: 1.0,
            body: body(label, 0),
        });
    edits.push(Edit::SetRow(TOTAL_ID, row.collect()));
    edits
}
/// A run that was saved as it went.
fn train(repo: &mut Repository, ticks: u64) -> (Store<'static>, Evolution<Rules>) {
    let first = commit(&Store::new(), &[], &graph()).unwrap();
    repo.publish("main", &first, &[]).unwrap();
    let mut store = repo.load(Verify::OnRead).unwrap();
    store.hold_at_most(GRAPH);
    let options = Options {
        held_ticks: HELD,
        held_evidence: 4_000,
        ..Options::DEFAULT
    };
    let start = Graph::open(&store, first.pin()).unwrap();
    let mut evolution = Evolution::new(Rules, &start, options).unwrap();
    let sessions = Arc::new(Sessions::of(repo, Bits, ROOM).unwrap());
    for tick in 0..ticks {
        let seen = [(1, tick as f64), (LEARNER, tick as f64)];
        evolution.observe(&mut store, seen).unwrap();
        if (tick + 1) % SAVE_EVERY == 0 {
            sessions.save_evolution(repo, NAME, &mut evolution).unwrap();
        }
    }
    store.hold_at_most(GRAPH);
    (store, evolution)
}
/// The most that each of these calls had in memory beyond what was there before.
fn calls(ticks: u64) -> [(&'static str, isize); 4] {
    let scratch = Scratch::new();
    let file = scratch.0.join("graph");
    let mut repo = Repository::create(&file, Durability::System).unwrap();
    let (mut store, mut evolution) = train(&mut repo, ticks);
    let total =
        |evolution: &Evolution<Rules>| *evolution.session().value(ticks - 1, TOTAL_ID).unwrap();
    let before = total(&evolution);
    let mut value = 0.0;
    let out = ["correction", "probe", "on demand", "settling"].map(|name| {
        let demands = |options: &mut Options, evaluation| options.evaluation = evaluation;
        if name == "on demand" {
            evolution.change_options(|options| demands(options, Evaluation::OnDemand));
        }
        if name == "settling" {
            evolution.intervene(&mut store, 1, 2, Some(7.0)).unwrap();
        }
        store.hold_at_most(GRAPH);
        let live = LIVE.get();
        PEAK.set(live);
        match name {
            "correction" => _ = evolution.intervene(&mut store, 1, 2, Some(3.0)).unwrap(),
            "probe" => evolution.probe(|probe| {
                probe.intervene(&mut store, 1, 2, Some(5.0)).unwrap();
            }),
            "on demand" => {
                evolution.intervene(&mut store, 1, 2, Some(9.0)).unwrap();
                evolution.demand(&store, ticks - 1, [TOTAL_ID]).unwrap();
                value = total(&evolution);
            }
            _ => _ = evolution.settle(&store).unwrap(),
        }
        (name, PEAK.get() - live)
    });
    assert_eq!(value, before + 9.0);
    assert_eq!(total(&evolution), before + 7.0);
    out
}
#[test]
fn a_call_far_back_does_not_keep_the_graphs_that_it_passes() {
    let mut too_much = vec![];
    for ((name, few), (_, many)) in calls(FEW).into_iter().zip(calls(MANY)) {
        let each = (many - few) / (MANY - FEW) as isize;
        println!("{name}: {few} and {many} bytes at most, {each} a tick");
        if each > EACH_TICK {
            too_much.push((name, each));
        }
    }
    assert!(too_much.is_empty(), "{too_much:?}");
}
