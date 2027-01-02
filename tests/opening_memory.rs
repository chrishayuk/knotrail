#![cfg(all(feature = "compute", feature = "sqlite"))]
//! What opening a session takes in memory at most, with the same limits after few and
//! after many ticks. It may grow by a fixed number of bytes for each tick, which stand
//! for its commit and its entry, and never by what was observed or computed there.
//!
//! **Windows into the directories of segments are counted apart.** With a limit as small
//! as here, at most 32 of each segment are held, and there are more segments after more
//! commits until sixteen of them are joined. So their number goes up and down with the
//! length: opening took 2.1 MB after 4,000 ticks and 1.7 MB after 6,000. Between any two lengths that says nothing
//! about what each tick takes.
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
    static WINDOWS: Cell<isize> = const { Cell::new(0) };
    static MOST_WINDOWS: Cell<isize> = const { Cell::new(0) };
}
/// A window has this size, and nothing else has. If that changes, windows count as the
/// rest, and the test fails.
const WINDOW: usize = 4_032;
/// So many are held of one segment, and one more is read before another one goes.
const OF_SEGMENT: isize = 32;

fn count(size: usize, times: isize) {
    let (live, peak, by) = match size {
        WINDOW => (&WINDOWS, &MOST_WINDOWS, times),
        _ => (&LIVE, &PEAK, times * size as isize),
    };
    // A thread that ends has nothing to count any more.
    _ = live.try_with(|live| {
        live.set(live.get() + by);
        _ = peak.try_with(|peak| peak.set(peak.get().max(live.get())));
    });
}
// SAFETY: every call is passed on to the system's allocator unchanged.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        count(layout.size(), 1);
        System.alloc(layout)
    }
    unsafe fn dealloc(&self, pointer: *mut u8, layout: Layout) {
        count(layout.size(), -1);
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
/// Commit, number and digest of an entry are 72 bytes. While opening, the commits are
/// there up to three times, and each list has room for an eighth more.
const EACH_TICK: isize = 260;
/// Checkpoints name the commits again, and one is read at a time.
const WITH_CHECKPOINTS: isize = 400;
const FEW: u64 = 500;
const MANY: u64 = 2_000;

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
#[derive(Clone, Copy, Debug)]
struct Plan {
    /// Cells observed at each tick.
    seen: u64,
    /// Ticks from one verified checkpoint to the next, if there are any.
    checkpoints: Option<u64>,
    /// Whether it was trained within limits too. Otherwise its rows say that nothing is
    /// lost.
    is_limited: bool,
}
fn limits() -> Options {
    Options {
        held_ticks: 5,
        held_evidence: 4_000,
        ..Options::DEFAULT
    }
}
fn observed(plan: Plan, tick: u64) -> impl Iterator<Item = (Id, f64)> {
    let cells = (1..=plan.seen).map(move |cell| (cell, (tick * 7 + cell) as f64));
    cells.chain([(LEARNER, tick as f64)])
}
fn train(repo: &mut Repository, plan: Plan, ticks: u64) {
    let first = commit(&Store::new(), &[], &graph()).unwrap();
    repo.publish("main", &first, &[]).unwrap();
    let mut store = repo.load(Verify::OnRead).unwrap();
    let options = match plan.is_limited {
        true => limits(),
        false => Options::DEFAULT,
    };
    let start = Graph::open(&store, first.pin()).unwrap();
    let mut evolution = Evolution::new(Rules, &start, options).unwrap();
    let sessions = Arc::new(Sessions::of(repo, Bits, ROOM).unwrap());
    for tick in 0..ticks {
        evolution.observe(&mut store, observed(plan, tick)).unwrap();
        let done = tick + 1;
        if done % SAVE_EVERY == 0 {
            sessions.save_evolution(repo, NAME, &mut evolution).unwrap();
        }
        if plan.checkpoints.is_some_and(|every| done % every == 0) {
            let checkpoint = evolution.checkpoint(&store, &Bits).unwrap();
            sessions
                .save_evolution_checkpoint(repo, NAME, &mut evolution, &checkpoint)
                .unwrap();
            let log = sessions.log(repo, NAME).unwrap().unwrap();
            let entry = log.entries().last().unwrap().number();
            let mut again = repo.load(Verify::OnRead).unwrap();
            let receipt = log
                .verify_evolution(
                    entry,
                    Rules,
                    &Bits,
                    &mut again,
                    Options::DEFAULT,
                    Budget::UNLIMITED,
                )
                .unwrap();
            assert!(evolution.admit(&receipt).unwrap());
            sessions.save_evolution(repo, NAME, &mut evolution).unwrap();
        }
    }
}
/// The most that opening had in memory beyond what was there before, without windows.
fn opening(plan: Plan, ticks: u64) -> isize {
    let scratch = Scratch::new();
    let file = scratch.0.join("graph");
    train(
        &mut Repository::create(&file, Durability::System).unwrap(),
        plan,
        ticks,
    );
    let mut repo = Repository::open(&file, Durability::System).unwrap();
    let mut store = repo.load(Verify::OnRead).unwrap();
    store.hold_at_most(GRAPH);
    let sessions = Arc::new(Sessions::of(&mut repo, Bits, ROOM).unwrap());
    let db = rusqlite::Connection::open(&file).unwrap();
    let count = "SELECT count(*) FROM knotrail_segment";
    let segments: i64 = db.query_row(count, [], |r| r.get(0)).unwrap();
    drop(db);
    let (before, windows) = (LIVE.get(), WINDOWS.get());
    PEAK.set(before);
    MOST_WINDOWS.set(windows);
    let opened = sessions.open_evolution(&repo, NAME, Rules, &mut store, limits());
    let peak = PEAK.get() - before;
    let windows = MOST_WINDOWS.get() - windows;
    println!("{ticks} ticks: {windows} windows of {segments} segments");
    assert!(windows > 0 && windows <= OF_SEGMENT * segments as isize + 1);
    let mut evolution = opened.unwrap().unwrap();
    assert_eq!(evolution.session().ticks(), ticks);
    // It goes on as if nothing had happened.
    evolution
        .observe(&mut store, observed(plan, ticks))
        .unwrap();
    sessions
        .save_evolution(&mut repo, NAME, &mut evolution)
        .unwrap();
    peak
}
#[test]
fn opening_takes_no_memory_for_what_was_observed_or_computed() {
    let mut too_much = vec![];
    for (seen, checkpoints, is_limited) in [
        (CELLS, None, true),
        (CELLS, None, false),
        (4, None, true),
        (4, Some(100), true),
    ] {
        let plan = Plan {
            seen,
            checkpoints,
            is_limited,
        };
        let (few, many) = (opening(plan, FEW), opening(plan, MANY));
        let each = (many - few) / (MANY - FEW) as isize;
        println!("{plan:?}: {few} and {many} bytes at most, {each} a tick");
        let most = match checkpoints {
            Some(_) => WITH_CHECKPOINTS,
            None => EACH_TICK,
        };
        if each > most {
            too_much.push((plan, each));
        }
    }
    assert!(too_much.is_empty(), "{too_much:?}");
}
