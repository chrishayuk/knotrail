#![cfg(all(feature = "compute", feature = "sqlite"))]
//! What the first tick after a restart costs, by counting the uses that the
//! consumer is asked about.
#[path = "saved/scratch.rs"]
mod scratch;

use knotrail::{compute::*, ordered2::*, pin, Pin};
use rusqlite::Connection;
use scratch::Scratch;
use std::sync::{
    atomic::{AtomicU64, Ordering::Relaxed},
    Arc,
};

/// Occurrences that each read the one before. The first also reads itself one tick
/// ago in one part of ten.
const PART: u64 = 10;
const NAME: &str = "main";
const OPTIONS: Options = Options {
    operations: 1 << 24,
    evaluation: Evaluation::OnDemand,
    ..Options::DEFAULT
};

#[derive(Clone, Default)]
struct Sums(Arc<AtomicU64>);
impl Operations for Sums {
    type Value = u64;
    type Error = ();
    fn version(&self) -> Pin {
        [6; 32]
    }
    fn identity(&self, value: &u64) -> Pin {
        pin(&value.to_le_bytes())
    }
    fn delay(&self, edge: &Outgoing<'_>) -> u64 {
        self.0.fetch_add(1, Relaxed);
        u64::from(edge.record.label == "EARLIER")
    }
    fn run(&self, call: Call<'_, u64>) -> Result<u64, ()> {
        let inputs = call.inputs.iter().filter_map(|input| input.value());
        Ok(call.observed.unwrap_or(&call.node.id) + inputs.sum::<u64>())
    }
}
struct Numbers;
impl Codec for Numbers {
    type Value = u64;
    fn version(&self) -> Pin {
        [7; 32]
    }
    fn encode(&self, value: &u64) -> Vec<u8> {
        value.to_le_bytes().to_vec()
    }
    fn decode(&self, bytes: &[u8]) -> Option<u64> {
        Some(u64::from_le_bytes(bytes.try_into().ok()?))
    }
}
fn graph(occurrences: u64) -> Vec<Edit> {
    let body = |name| Body::new(name, 1, &[]).unwrap();
    let reads = |id, target, name| EdgeDecl {
        id,
        target,
        port: 0,
        weight: 1.0,
        body: body(name),
    };
    let row = |id| match id % PART {
        1 if id % (10 * PART) == 1 => Some(Edit::SetRow(id, vec![reads(id, id, "EARLIER")])),
        1 => None,
        _ => Some(Edit::SetRow(id, vec![reads(id, id - 1, "NOW")])),
    };
    let nodes = (1..=occurrences).map(|id| Edit::PutNode(id, body("Sum")));
    nodes.chain((1..=occurrences).filter_map(row)).collect()
}
/// Uses asked about by the first tick and by the second one, each with the results
/// that it changed: without a stop, after a restart, and after restarts that lost
/// one result, half of them and all.
fn uses(occurrences: u64, is_indexed: bool) -> [[u64; 2]; 5] {
    let scratch = Scratch::new();
    let file = scratch.0.join("graph");
    let mut repo = Repository::create(&file, Durability::System).unwrap();
    let mut store = Store::new();
    let first = commit(&store, &[], &graph(occurrences)).unwrap();
    repo.publish("main", &first, &[]).unwrap();
    let tip = first.admit(&mut store).unwrap();
    let g = Graph::open(&store, tip).unwrap();
    let mut one = Session::new(Sums::default(), &g, OPTIONS).unwrap();
    for _ in 0..3 {
        one.observe(&g, []).unwrap();
    }
    one.settle(&g).unwrap();
    let sessions = Arc::new(Sessions::of(&mut repo, Numbers, 1 << 30).unwrap());
    sessions.save(&mut repo, NAME, &mut one).unwrap();
    if is_indexed {
        let index = DeclaredIndex::build(&Sums::default(), &g).unwrap();
        sessions.save_index(&mut repo, NAME, &index).unwrap();
    }
    let store = repo.load(Verify::OnRead).unwrap();
    let g = Graph::open(&store, tip).unwrap();
    let open = || {
        let opened = sessions.open(&repo, NAME, Sums::default(), &store, OPTIONS);
        opened.unwrap().unwrap()
    };
    let whole = open();
    let db = Connection::open(&file).unwrap();
    let without = |which: &str| {
        let sql = format!("DELETE FROM knotrail_placed WHERE {which}");
        assert!(db.execute(&sql, []).unwrap() > 0);
        open()
    };
    let lossy = without("node=1");
    let half = without("node%2=0");
    let nothing = without("1");
    let mut two_ticks = |mut session: Session<Sums>| {
        [0, 1].map(|_| {
            session.operations().0.store(0, Relaxed);
            session.observe(&g, []).unwrap();
            // The end of the first part, which is above the first of all.
            let last = session.ticks() - 1;
            session.demand(&g, last, [PART]).unwrap();
            let asked = session.operations().0.load(Relaxed);
            let right = (last + 1) + (2..=PART).sum::<u64>();
            assert_eq!(session.value(last, PART), Some(&right));
            asked
        })
    };
    [one, whole, lossy, half, nothing].map(&mut two_ticks)
}
#[test]
fn the_first_tick_after_a_restart_asks_about_each_use_once() {
    for is_indexed in [false, true] {
        for occurrences in [1_000, 10_000] {
            let [never, whole, lost @ ..] = uses(occurrences, is_indexed);
            println!("{occurrences} {is_indexed}: {never:?} {whole:?} {lost:?}");
            // Who opened with an index asks about a part when it first meets it.
            let more = if is_indexed { PART } else { 0 };
            // Who never stopped has kept what it read, and asks nothing again. After a
            // restart that is lost, and each that reads an earlier tick is met once.
            assert_eq!(never, [0, 0], "{occurrences}");
            assert!(
                whole[0] <= occurrences / PART + more,
                "{occurrences}: {whole:?}"
            );
            assert!(whole[1] <= more, "{occurrences}: {whole:?}");
            for lossy in lost {
                // Once a little more, and never again.
                assert!(lossy[0] <= whole[0] + PART, "{occurrences}: {lossy:?}");
                assert_eq!(lossy[1], whole[1], "{occurrences}");
            }
        }
    }
}
/// The numbers in `docs/compute.md`.
#[test]
#[ignore = "takes a while"]
fn the_same_with_many_occurrences() {
    for is_indexed in [false, true] {
        println!("{is_indexed}: {:?}", uses(100_000, is_indexed));
    }
}
/// The first tick after opening when only ten occurrences read an earlier one, and
/// each has nine above it. Run with `--release -- --ignored --nocapture`.
#[test]
#[ignore = "a measurement"]
fn what_the_first_tick_costs_with_few_affected() {
    const FEW: u64 = 10;
    for (occurrences, is_indexed) in [10_000, 100_000]
        .into_iter()
        .flat_map(|n| [(n, true), (n, false)])
    {
        let scratch = Scratch::new();
        let file = scratch.0.join("graph");
        let mut repo = Repository::create(&file, Durability::System).unwrap();
        let mut store = Store::new();
        let is_kept = |edit: &Edit| match edit {
            Edit::SetRow(id, _) => id % PART != 1 || *id < 10 * PART * FEW,
            _ => true,
        };
        let edits: Vec<Edit> = graph(occurrences).into_iter().filter(is_kept).collect();
        let first = commit(&store, &[], &edits).unwrap();
        repo.publish("main", &first, &[]).unwrap();
        let tip = first.admit(&mut store).unwrap();
        let g = Graph::open(&store, tip).unwrap();
        let mut one = Session::new(Sums::default(), &g, OPTIONS).unwrap();
        for _ in 0..3 {
            one.observe(&g, []).unwrap();
        }
        one.settle(&g).unwrap();
        let sessions = Arc::new(Sessions::of(&mut repo, Numbers, 1 << 30).unwrap());
        sessions.save(&mut repo, NAME, &mut one).unwrap();
        if is_indexed {
            let index = DeclaredIndex::build(&Sums::default(), &g).unwrap();
            sessions.save_index(&mut repo, NAME, &index).unwrap();
        }
        let store = repo.load(Verify::OnRead).unwrap();
        let g = Graph::open(&store, tip).unwrap();
        let db = Connection::open(&file).unwrap();
        let open = |name, lost: &str| {
            db.execute_batch(lost).unwrap();
            let began = std::time::Instant::now();
            let opened = sessions.open(&repo, NAME, Sums::default(), &store, OPTIONS);
            (name, opened.unwrap().unwrap(), began.elapsed())
        };
        let ways = [
            ("never stopped", one, Default::default()),
            open("all rows", ""),
            open("one row lost", "DELETE FROM knotrail_placed WHERE node=5"),
            open("no rows", "DELETE FROM knotrail_placed"),
        ];
        for (name, mut session, opening) in ways {
            print!("{occurrences:>6} index {is_indexed:<5} {name:<13} opened {opening:>9.2?}");
            for tick in ["first", "second"] {
                session.operations().0.store(0, Relaxed);
                let began = std::time::Instant::now();
                session.observe(&g, []).unwrap();
                let observed = began.elapsed();
                let invalidated = session.spent().invalidated;
                let last = session.ticks() - 1;
                session.demand(&g, last, [PART]).unwrap();
                let asked = session.operations().0.load(Relaxed);
                let demanded = began.elapsed() - observed;
                print!(" | {tick} {observed:>9.2?} + {demanded:>9.2?} asked {asked:>3} put in doubt {invalidated}");
            }
            println!();
        }
    }
}
