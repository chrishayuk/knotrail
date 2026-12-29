#![cfg(all(feature = "compute", feature = "sqlite"))]
//! What a save writes to say which places without a row are paid for.
#[path = "saved/scratch.rs"]
mod scratch;

use knotrail::{compute::*, ordered2::*, pin, Id, Pin};
use scratch::Scratch;
use std::{collections::BTreeMap, sync::Arc, time::Instant};

/// Adds what it reads to its own number or what was observed.
struct Sums;
impl Operations for Sums {
    type Value = u64;
    type Error = ();
    fn version(&self) -> Pin {
        [1; 32]
    }
    fn identity(&self, value: &u64) -> Pin {
        pin(&value.to_le_bytes())
    }
    fn run(&self, call: Call<'_, u64>) -> Result<u64, ()> {
        let read = call.inputs.iter().filter_map(|input| input.value());
        Ok(read.sum::<u64>() + call.observed.unwrap_or(&call.node.id))
    }
}
struct Plain;
impl Codec for Plain {
    type Value = u64;
    fn version(&self) -> Pin {
        [3; 32]
    }
    fn encode(&self, value: &u64) -> Vec<u8> {
        value.to_le_bytes().to_vec()
    }
    fn decode(&self, bytes: &[u8]) -> Option<u64> {
        Some(u64::from_le_bytes(bytes.try_into().ok()?))
    }
}
const ROOMY: u64 = 1 << 34;
/// One page in the log of SQLite, with what stands before it.
const FRAME: u64 = 4096 + 24;

/// So many occurrences that all read the first one.
struct World {
    dir: Scratch,
    repo: Repository,
    store: Store<'static>,
    first: Pin,
}
impl World {
    fn new(nodes: Id) -> Self {
        let dir = Scratch::new();
        let mut repo = Repository::create(&dir.0.join("graph"), Durability::System).unwrap();
        let body = || Body::new("Sums", 1, &[]).unwrap();
        let mut edits: Vec<_> = (1..=nodes).map(|id| Edit::PutNode(id, body())).collect();
        edits.extend((2..=nodes).map(|id| {
            let read = EdgeDecl {
                id: nodes + id,
                target: 1,
                port: 0,
                weight: 1.0,
                body: body(),
            };
            Edit::SetRow(id, vec![read])
        }));
        let first = commit(&Store::new(), &[], &edits).unwrap();
        repo.publish("base", &first, &[]).unwrap();
        let store = repo.load(Verify::OnRead).unwrap();
        let first = first.pin();
        Self {
            dir,
            repo,
            store,
            first,
        }
    }
    fn graph(&self) -> Graph<'_> {
        Graph::open(&self.store, self.first).unwrap()
    }
    fn db(&self) -> rusqlite::Connection {
        rusqlite::Connection::open(self.dir.0.join("graph")).unwrap()
    }
    /// Every part of the list. None are there before v0.10.
    fn list(&self) -> BTreeMap<i64, Vec<u8>> {
        let db = self.db();
        let Ok(mut find) = db.prepare("SELECT part,content FROM knotrail_dropped") else {
            return BTreeMap::new();
        };
        let rows = find.query_map([], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
        rows.map(Result::unwrap).collect()
    }
    /// The parts that this save writes, their bytes, and the pages of all that it writes.
    fn save(&mut self, session: &mut Session<Sums>) -> (usize, usize, u64) {
        let before = self.list();
        let empty = "PRAGMA wal_checkpoint(TRUNCATE)";
        self.db().query_row(empty, [], |_| Ok(())).unwrap();
        let sessions = Arc::new(Sessions::of(&mut self.repo, Plain, ROOMY).unwrap());
        sessions.save(&mut self.repo, "one", session).unwrap();
        let log = std::fs::metadata(self.dir.0.join("graph-wal"));
        let pages = log.map_or(0, |log| log.len() / FRAME);
        let after = self.list();
        let new = after
            .iter()
            .filter(|(part, content)| before.get(part) != Some(content));
        let bytes: Vec<usize> = new.map(|(_, content)| content.len()).collect();
        (bytes.len(), bytes.iter().sum(), pages)
    }
    fn session(&self, ticks: u64, held_ticks: u64) -> Session<Sums> {
        let options = Options {
            held_ticks,
            ..Options::DEFAULT
        };
        let mut session = Session::new(Sums, &self.graph(), options).unwrap();
        for tick in 0..ticks {
            session.observe(&self.graph(), [(1, 7 * tick)]).unwrap();
        }
        session.change_options(|options| options.evaluation = Evaluation::OnDemand);
        session
    }
    /// So many changes far apart, and nobody asks for what they reach.
    fn scattered(&self, session: &mut Session<Sums>, changes: u64) {
        let apart = session.ticks() / changes;
        for n in 0..changes {
            let changed = session.intervene(&self.graph(), n * apart, 1, Some(n));
            changed.unwrap();
        }
    }
}
/// **A new tick leaves alone what the list says of the ticks before it,** and so does a
/// change of another tick.
#[test]
fn a_save_writes_only_the_part_of_the_list_that_changed() {
    let mut world = World::new(600);
    let mut session = world.session(400, 20);
    world.save(&mut session);
    world.scattered(&mut session, 100);
    let (parts, ..) = world.save(&mut session);
    assert!(parts > 20, "{parts}");
    for tick in 400..410 {
        session.observe(&world.graph(), [(1, tick)]).unwrap();
        // The head, the end of the list, and what no longer fits into it.
        let (parts, ..) = world.save(&mut session);
        assert!(parts <= 3, "{parts} at {tick}");
    }
    for tick in [2, 201, 399] {
        session.intervene(&world.graph(), tick, 1, Some(5)).unwrap();
        let (parts, ..) = world.save(&mut session);
        assert!(parts <= 5, "{parts} for a change of {tick}");
    }
}
/// Run by hand, for docs/dropped-ranges.md.
#[test]
#[ignore = "measures"]
fn sizes() {
    for (nodes, ticks, held_ticks) in [(811, 2000, 100), (10_000, 200, 20)] {
        for (name, changes) in [("nothing changed", 0), ("100 changes far apart", 100)] {
            println!("\n{nodes} occurrences, {ticks} ticks, {held_ticks} held, {name}");
            let mut world = World::new(nodes);
            let mut session = world.session(ticks, held_ticks);
            if changes > 0 {
                world.save(&mut session);
                world.scattered(&mut session, changes);
            }
            let show = |what: &str, world: &World, (parts, bytes, pages): (usize, usize, u64)| {
                let whole = world.list();
                let len: usize = whole.values().map(Vec::len).sum();
                println!(
                    "{what:24} list {len:7} B in {:4} parts, written {bytes:7} B in {parts:4}, all pages {pages:6}",
                    whole.len()
                );
            };
            let saved = world.save(&mut session);
            show("the save", &world, saved);
            for _ in 0..2 {
                let tick = session.ticks();
                session.observe(&world.graph(), [(1, tick)]).unwrap();
                let saved = world.save(&mut session);
                show("one more tick", &world, saved);
            }
            let last = session.ticks() - 1;
            session.demand(&world.graph(), last, 1..=nodes).unwrap();
            let saved = world.save(&mut session);
            show("the last tick asked for", &world, saved);
            let middle = ticks / 2 + 1;
            session
                .intervene(&world.graph(), middle, 1, Some(3))
                .unwrap();
            let saved = world.save(&mut session);
            show("one change in the middle", &world, saved);
            let times = (0..7).map(|_| {
                let sessions = Arc::new(Sessions::of(&mut world.repo, Plain, ROOMY).unwrap());
                let start = Instant::now();
                let opened = sessions.open(
                    &world.repo,
                    "one",
                    Sums,
                    &world.store,
                    session.options().clone(),
                );
                let time = start.elapsed();
                assert!(opened.unwrap().is_some());
                time
            });
            println!("opening, best of 7: {:?}", times.min().unwrap());
        }
    }
}
