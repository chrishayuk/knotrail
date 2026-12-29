#![cfg(all(feature = "compute", feature = "sqlite"))]
//! What a save says of results that are not in memory, and what the next opening makes of
//! it. A result that was there is restored, and one that was in doubt is charged for.
#[path = "saved/scratch.rs"]
mod scratch;

use knotrail::{compute::*, ordered2::*, pin, Id, Pin};
use scratch::Scratch;
use std::sync::Arc;

/// Adds what it reads to its own number or what was observed.
struct Sums;
impl Operations for Sums {
    type Value = u64;
    type Error = Id;
    fn version(&self) -> Pin {
        [1; 32]
    }
    fn identity(&self, value: &u64) -> Pin {
        pin(&value.to_le_bytes())
    }
    fn run(&self, call: Call<'_, u64>) -> Result<u64, Id> {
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
const NODES: Id = 6;
const TICKS: u64 = 10;
const ROOMY: u64 = 1 << 24;

/// Six occurrences of which each reads the one before it.
struct World {
    _dir: Scratch,
    repo: Repository,
    store: Store<'static>,
    first: Pin,
}
impl World {
    fn new() -> Self {
        let dir = Scratch::new();
        let mut repo = Repository::create(&dir.0.join("graph"), Durability::System).unwrap();
        let body = || Body::new("Sums", 1, &[]).unwrap();
        let mut edits: Vec<_> = (1..=NODES).map(|id| Edit::PutNode(id, body())).collect();
        edits.extend((2..=NODES).map(|id| {
            let read = EdgeDecl {
                id: 100 + id,
                target: id - 1,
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
            _dir: dir,
            repo,
            store,
            first,
        }
    }
    fn graph(&self) -> Graph<'_> {
        Graph::open(&self.store, self.first).unwrap()
    }
    fn save(&mut self, room: u64, name: &str, session: &mut Session<Sums>) {
        let sessions = Arc::new(Sessions::of(&mut self.repo, Plain, room).unwrap());
        sessions.save(&mut self.repo, name, session).unwrap();
    }
    fn open(&mut self, held_ticks: u64) -> Session<Sums> {
        let sessions = Arc::new(Sessions::of(&mut self.repo, Plain, ROOMY).unwrap());
        let options = Options {
            held_ticks,
            evaluation: Evaluation::OnDemand,
            ..Options::DEFAULT
        };
        let opened = sessions.open(&self.repo, "one", Sums, &self.store, options);
        opened.unwrap().unwrap()
    }
    /// One that holds so many ticks and was saved after each of them.
    fn saved(&mut self, held_ticks: u64) -> Session<Sums> {
        let options = Options {
            held_ticks,
            ..Options::DEFAULT
        };
        let mut session = Session::new(Sums, &self.graph(), options).unwrap();
        for tick in 0..TICKS {
            session.observe(&self.graph(), [(1, 1000 * tick)]).unwrap();
            self.save(ROOMY, "one", &mut session);
        }
        session.change_options(|options| options.evaluation = Evaluation::OnDemand);
        session
    }
}
/// The logical work of the last tick, which was in doubt when it was saved.
#[test]
fn what_was_in_doubt_is_charged_for_however_little_was_held() {
    let spent = [u64::MAX, 3, 0].map(|held_ticks| {
        let mut world = World::new();
        let mut session = world.saved(held_ticks);
        session
            .intervene(&world.graph(), TICKS - 1, 1, Some(5))
            .unwrap();
        world.save(ROOMY, "one", &mut session);
        let lost = (0..TICKS).filter(|tick| session.status(*tick, NODES) == Some(Status::Lost));
        assert_eq!(lost.count() as u64, TICKS.saturating_sub(held_ticks.max(1)));
        let mut opened = world.open(u64::MAX);
        opened.demand(&world.graph(), TICKS - 1, [NODES]).unwrap();
        assert_eq!(opened.value(TICKS - 1, NODES), Some(&25));
        opened.spent()
    });
    assert_eq!(spent[0].logical.operations, NODES);
    for less in &spent[1..] {
        assert_eq!(less.logical, spent[0].logical);
        assert_eq!(less.restoring, Work::default());
    }
}
/// Another session needed the room, so the rows were gone when this one was opened. It is
/// saved again before anybody asked for them. They still count as lost and nobody pays.
#[test]
fn what_had_no_row_when_it_was_opened_is_still_lost_after_the_next_save() {
    for held_ticks in [u64::MAX, 3, 0] {
        let mut world = World::new();
        world.saved(held_ticks);
        let mut other = Session::new(Sums, &world.graph(), Options::DEFAULT).unwrap();
        world.save(0, "other", &mut other);

        let mut opened = world.open(held_ticks);
        assert_eq!(opened.status(2, NODES), Some(Status::Lost));
        opened
            .intervene(&world.graph(), TICKS - 1, 1, Some(5))
            .unwrap();
        for _ in 0..2 {
            world.save(ROOMY, "one", &mut opened);
            opened = world.open(held_ticks);
        }
        opened.change_options(|options| options.held_ticks = u64::MAX);
        opened.demand(&world.graph(), 2, [NODES]).unwrap();
        assert_eq!(opened.value(2, NODES), Some(&2020));
        assert_eq!(opened.spent().logical, Work::default(), "{held_ticks}");
        assert_eq!(opened.spent().restoring.operations, NODES, "{held_ticks}");
    }
}
/// Whoever only looks at an old result changes nothing. Its row stays, so there is no gap,
/// and what is in doubt elsewhere is charged as before.
#[test]
fn looking_at_an_old_result_costs_no_row() {
    let charged = [u64::MAX, 3].map(|held_ticks| {
        let mut world = World::new();
        let mut session = world.saved(held_ticks);
        session.demand(&world.graph(), 2, [NODES]).unwrap();
        session.probe(|probe| {
            probe.demand(&world.graph(), 3, [NODES]).unwrap();
        });
        world.save(ROOMY, "one", &mut session);
        let mut opened = world.open(u64::MAX);
        let old: Vec<bool> = (1..=NODES)
            .map(|id| opened.value(2, id).is_some())
            .collect();
        opened.demand(&world.graph(), TICKS - 1, [NODES]).unwrap();
        let spent = opened.spent();
        (old, spent.logical.operations, spent.restoring.operations)
    });
    assert_eq!(charged[0], charged[1]);
}
/// The same for a limit that goes up for a while. What was brought back goes again, and
/// its rows stay.
#[test]
fn settling_with_more_room_for_a_while_costs_no_row() {
    let mut world = World::new();
    let mut session = world.saved(3);
    session.change_options(|options| options.held_ticks = u64::MAX);
    session.settle(&world.graph()).unwrap();
    session.change_options(|options| options.held_ticks = 3);
    session.settle(&world.graph()).unwrap();
    assert_eq!(session.status(2, NODES), Some(Status::Lost));
    world.save(ROOMY, "one", &mut session);
    let opened = world.open(u64::MAX);
    assert!((0..TICKS).all(|tick| opened.value(tick, NODES).is_some()));
}
/// No list says what was in doubt, as after a save by v0.9.0, and everything else had a
/// row. Then another session needs the room. Nobody can tell the two apart from then on,
/// so a call pays for both.
#[test]
fn a_first_gap_without_a_list_makes_nothing_free() {
    let mut world = World::new();
    let mut session = world.saved(u64::MAX);
    session
        .intervene(&world.graph(), TICKS - 1, 1, Some(5))
        .unwrap();
    world.save(ROOMY, "one", &mut session);
    let db = rusqlite::Connection::open(world._dir.0.join("graph")).unwrap();
    db.execute_batch("DROP TABLE knotrail_dropped").unwrap();
    let mut opened = world.open(u64::MAX);
    assert!(!opened.owes());
    opened.demand(&world.graph(), TICKS - 1, [NODES]).unwrap();
    assert_eq!(opened.spent().logical.operations, NODES);

    let mut other = Session::new(Sums, &world.graph(), Options::DEFAULT).unwrap();
    world.save(0, "other", &mut other);
    let mut opened = world.open(u64::MAX);
    assert!(opened.owes());
    opened.demand(&world.graph(), TICKS - 1, [NODES]).unwrap();
    assert_eq!(opened.value(TICKS - 1, NODES), Some(&25));
    assert_eq!(opened.spent().logical.operations, NODES);
    // And still if it is saved before the rest is settled.
    world.save(ROOMY, "one", &mut opened);
    let mut opened = world.open(u64::MAX);
    assert!(opened.owes());
    opened.settle(&world.graph()).unwrap();
    assert!(!opened.owes());
    assert_eq!(opened.spent().restoring, Work::default());
}
impl Evolve for Sums {
    fn is_editor(&self, node: &Occurrence<'_>) -> bool {
        node.id == 1
    }
    fn edits(&self, _: &Occurrence<'_>, value: &u64) -> Vec<Edit> {
        let body = Body::new("Sums", 1, &[]).unwrap();
        vec![Edit::PutNode(1000 + value % 3, body)]
    }
}
/// An evolution loses its list and the row of one tick. All results are there and nothing had
/// a gap, but its graphs are learned again, and then nobody knows which results hold.
#[test]
fn a_tick_lost_together_with_the_list_makes_nothing_free() {
    let options = Options {
        evaluation: Evaluation::OnDemand,
        ..Options::DEFAULT
    };
    for is_copy in [false, true] {
        let mut world = World::new();
        let mut one = Evolution::new(Sums, &world.graph(), options.clone()).unwrap();
        for tick in 0..TICKS {
            one.observe(&mut world.store, [(1, tick)]).unwrap();
        }
        one.settle(&world.store).unwrap();
        one.intervene(&mut world.store, 2, 1, Some(77)).unwrap();
        let sessions = Arc::new(Sessions::of(&mut world.repo, Plain, ROOMY).unwrap());
        sessions
            .save_evolution(&mut world.repo, "one", &mut one)
            .unwrap();
        one.settle(&world.store).unwrap();
        let due = one.session().spent().logical.operations;
        assert!(due > 0);
        let db = rusqlite::Connection::open(world._dir.0.join("graph")).unwrap();
        db.execute_batch("DELETE FROM knotrail_dropped; DELETE FROM knotrail_tick WHERE tick=0")
            .unwrap();
        drop(db);
        let mut repo = Repository::open(&world._dir.0.join("graph"), Durability::System).unwrap();
        if is_copy {
            repo = repo.backup(&world._dir.0.join("copy")).unwrap();
        }
        let mut store = repo.load(Verify::OnRead).unwrap();
        let sessions = Arc::new(Sessions::of(&mut repo, Plain, ROOMY).unwrap());
        let opened = sessions.open_evolution(&repo, "one", Sums, &mut store, options.clone());
        let mut opened = opened.unwrap().unwrap();
        opened.settle(&store).unwrap();
        for tick in 0..TICKS {
            let value = opened.session().value(tick, NODES);
            assert_eq!(value, one.session().value(tick, NODES));
        }
        let spent = opened.session().spent();
        assert_eq!(spent.restoring, Work::default());
        assert!(spent.logical.operations >= due);
    }
}
/// Somebody lets go of all results, and then the list is lost too. Nothing counts the results
/// of the session any more, so nobody can say what was in doubt.
#[test]
fn forgotten_results_without_a_list_are_paid_for() {
    let mut world = World::new();
    world.saved(u64::MAX);
    let sessions = Sessions::of(&mut world.repo, Plain, ROOMY).unwrap();
    sessions.forget_results(&mut world.repo).unwrap();
    let db = rusqlite::Connection::open(world._dir.0.join("graph")).unwrap();
    db.execute_batch("DELETE FROM knotrail_dropped").unwrap();
    let mut opened = world.open(u64::MAX);
    assert!(opened.owes());
    opened.settle(&world.graph()).unwrap();
    assert_eq!(opened.spent().logical.operations, TICKS * NODES);
    assert_eq!(opened.spent().restoring, Work::default());
}
/// Write a file again in which the first page of a tree of this table says that it is empty.
fn empty_root(file: &std::path::Path, table: &str) {
    let db = rusqlite::Connection::open(file).unwrap();
    db.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()))
        .unwrap();
    let root = "SELECT rootpage FROM sqlite_schema WHERE name=?1";
    let root: u32 = db.query_row(root, [table], |r| r.get(0)).unwrap();
    drop(db);
    let mut bytes = std::fs::read(file).unwrap();
    let page = (root as usize - 1) * 4096;
    bytes[page + 3..page + 5].fill(0);
    std::fs::write(file, bytes).unwrap();
}
/// The whole list of a session is lost, and so are rows or results, although nothing had a
/// gap. That looks like a file of v0.9.0, where all without a row is free. What was in doubt
/// is paid for all the same, and the session says that it does not know better.
#[test]
fn a_list_lost_together_with_results_makes_nothing_free() {
    for lost in ["knotrail_placed", "knotrail_result"] {
        for (is_page, is_copy) in [(false, false), (false, true), (true, false), (true, true)] {
            let at = format!("{lost}, a page {is_page}, a copy {is_copy}");
            let mut world = World::new();
            let mut session = world.saved(u64::MAX);
            session
                .intervene(&world.graph(), TICKS - 1, 1, Some(5))
                .unwrap();
            world.save(ROOMY, "one", &mut session);
            session.settle(&world.graph()).unwrap();
            let [file, damaged, to] = ["graph", "damaged", "copy"].map(|n| world._dir.0.join(n));
            let db = rusqlite::Connection::open(&file).unwrap();
            db.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()))
                .unwrap();
            std::fs::copy(&file, &damaged).unwrap();
            for table in [lost, "knotrail_dropped"] {
                match is_page {
                    true => empty_root(&damaged, table),
                    false => {
                        let db = rusqlite::Connection::open(&damaged).unwrap();
                        db.execute_batch(&format!("DELETE FROM {table}")).unwrap();
                    }
                }
            }
            world.repo = Repository::open(&damaged, Durability::System).unwrap();
            if is_copy {
                world.repo = world.repo.backup(&to).unwrap();
            }
            let mut opened = world.open(u64::MAX);
            assert!(opened.owes(), "{at}");
            opened.settle(&world.graph()).unwrap();
            for tick in 0..TICKS {
                assert_eq!(opened.value(tick, NODES), session.value(tick, NODES));
            }
            let spent = opened.spent();
            assert_eq!(spent.restoring, Work::default(), "{at}");
            assert!(spent.logical.operations >= NODES, "{at}");
        }
    }
}
/// Write a file again in which the last page of a tree of this table has lost half its rows.
fn hide_rows(file: &std::path::Path, table: &str) {
    let db = rusqlite::Connection::open(file).unwrap();
    db.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()))
        .unwrap();
    let root = "SELECT rootpage FROM sqlite_schema WHERE name=?1";
    let root: u32 = db.query_row(root, [table], |r| r.get(0)).unwrap();
    drop(db);
    let mut bytes = std::fs::read(file).unwrap();
    let mut page = (root as usize - 1) * 4096;
    while bytes[page] == 2 {
        let below = bytes[page + 8..page + 12].try_into().unwrap();
        page = (u32::from_be_bytes(below) as usize - 1) * 4096;
    }
    let rows = u16::from_be_bytes([bytes[page + 3], bytes[page + 4]]);
    assert!(rows > 0);
    bytes[page + 3..page + 5].copy_from_slice(&(rows / 2).to_be_bytes());
    std::fs::write(file, bytes).unwrap();
}
/// A page of the original hides rows of results, and the backup has the others. The list says
/// what was in doubt, so a call pays for that and no more. If the list is damaged too, nobody
/// knows it, and a call pays for everything. Nothing that was in doubt is ever free.
#[test]
fn what_a_backup_could_not_copy_is_paid_for() {
    for is_listed in [true, false] {
        let mut world = World::new();
        let mut session = world.saved(u64::MAX);
        session
            .intervene(&world.graph(), TICKS - 1, 1, Some(5))
            .unwrap();
        world.save(ROOMY, "one", &mut session);
        session.settle(&world.graph()).unwrap();
        let [file, damaged, to] = ["graph", "damaged", "copy"].map(|n| world._dir.0.join(n));
        let db = rusqlite::Connection::open(&file).unwrap();
        db.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()))
            .unwrap();
        std::fs::copy(&file, &damaged).unwrap();
        hide_rows(&damaged, "knotrail_placed");
        if !is_listed {
            hide_rows(&damaged, "knotrail_dropped");
        }

        let original = Repository::open(&damaged, Durability::System).unwrap();
        world.repo = original.backup(&to).unwrap();
        let mut opened = world.open(u64::MAX);
        opened.settle(&world.graph()).unwrap();
        for tick in 0..TICKS {
            assert_eq!(opened.value(tick, NODES), session.value(tick, NODES));
        }
        let paid = if is_listed { NODES } else { TICKS * NODES };
        assert_eq!(opened.spent().logical.operations, paid, "{is_listed}");
    }
}
/// Nobody knows what was in doubt, so all of it is paid for, and once. A call that is
/// refused halfway pays for what it keeps, and one that is only tried gives all of it back.
#[test]
fn what_is_paid_for_stays_so_after_an_undo() {
    type Undo = fn(&World, &mut Session<Sums>);
    let refused: Undo = |world, session| {
        let budget = session.options().budget.clone();
        session.change_options(|options| options.budget.physical.operations = NODES - 1);
        let refusal = session.demand(&world.graph(), TICKS - 1, [NODES]);
        assert!(refusal.is_err());
        session.change_options(|options| options.budget = budget);
    };
    let tried: Undo = |world, session| {
        session.probe(|probe| {
            probe.demand(&world.graph(), TICKS - 1, [NODES]).unwrap();
        });
    };
    for undo in [refused, tried] {
        let mut world = World::new();
        world.saved(u64::MAX);
        let mut other = Session::new(Sums, &world.graph(), Options::DEFAULT).unwrap();
        world.save(0, "other", &mut other);
        let db = rusqlite::Connection::open(world._dir.0.join("graph")).unwrap();
        db.execute_batch("DELETE FROM knotrail_dropped").unwrap();
        let mut opened = world.open(u64::MAX);
        assert!(opened.owes());
        let before = opened.spent().logical.operations;
        undo(&world, &mut opened);
        opened.demand(&world.graph(), TICKS - 1, [NODES]).unwrap();
        assert_eq!(opened.spent().logical.operations - before, NODES);
        assert_eq!(opened.spent().restoring, Work::default());
    }
}
/// Somebody lets go of all saved results between two saves. What was dropped from memory
/// has no row any more, so one that comes back needs a new one.
#[test]
fn what_comes_back_after_all_rows_were_forgotten_gets_one() {
    let mut world = World::new();
    let mut session = world.saved(3);
    let sessions = Sessions::of(&mut world.repo, Plain, ROOMY).unwrap();
    sessions.forget_results(&mut world.repo).unwrap();
    world.save(ROOMY, "one", &mut session);
    session.change_options(|options| options.held_ticks = u64::MAX);
    session.settle(&world.graph()).unwrap();
    assert_eq!(session.spent().logical, Work::default());
    world.save(ROOMY, "one", &mut session);
    let opened = world.open(u64::MAX);
    assert!((0..TICKS).all(|tick| opened.value(tick, NODES).is_some()));
}
/// What is in doubt is one step. A budget that cannot hold it says what it needs.
#[test]
fn a_step_for_what_is_in_doubt_says_what_it_needs() {
    let world = World::new();
    let options = Options {
        evaluation: Evaluation::OnDemand,
        ..Options::DEFAULT
    };
    let mut session = Session::new(Sums, &world.graph(), options).unwrap();
    session.observe(&world.graph(), []).unwrap();
    session.change_options(|options| options.budget.physical.operations = 1);
    let refusal = session.settle(&world.graph()).map(|_| ()).unwrap_err();
    let Refusal::NoProgress { tick, needs, .. } = refusal else {
        panic!("{refusal:?}");
    };
    assert_eq!((tick, needs.operations > 1), (None, true));
}
/// Giving up a result says that nobody needs it any more. To have it again is work, also
/// if a limit had dropped it before and its row was still in the file.
#[test]
fn what_was_released_is_charged_for_however_little_was_held() {
    for held_ticks in [u64::MAX, 3, 0] {
        for before in [5, TICKS] {
            let mut world = World::new();
            let mut session = world.saved(held_ticks);
            session.release(&world.graph(), before).unwrap();
            world.save(ROOMY, "one", &mut session);
            let mut opened = world.open(u64::MAX);
            assert_eq!(opened.status(2, NODES), None, "{held_ticks} {before}");
            opened.demand(&world.graph(), 2, [NODES]).unwrap();
            assert_eq!(opened.spent().logical.operations, NODES, "{held_ticks}");
        }
    }
}
/// Something was dropped before any save took it, so it has no row either. The save wrote
/// down what was in doubt, and that is charged for.
#[test]
fn what_was_in_doubt_beside_a_gap_is_charged_for() {
    let charged = [u64::MAX, 3].map(|held_ticks| {
        let mut world = World::new();
        let options = Options {
            held_ticks,
            ..Options::DEFAULT
        };
        let mut session = Session::new(Sums, &world.graph(), options).unwrap();
        for tick in 0..TICKS {
            session.observe(&world.graph(), [(1, 1000 * tick)]).unwrap();
        }
        session.change_options(|options| options.evaluation = Evaluation::OnDemand);
        session
            .intervene(&world.graph(), TICKS - 1, 1, Some(5))
            .unwrap();
        world.save(ROOMY, "one", &mut session);
        let mut opened = world.open(u64::MAX);
        opened.demand(&world.graph(), TICKS - 1, [NODES]).unwrap();
        assert_eq!(opened.value(TICKS - 1, NODES), Some(&25));
        let spent = opened.spent();
        [spent.logical.operations, spent.restoring.operations]
    });
    assert_eq!(charged, [[NODES, 0]; 2]);
}
/// The same after a save with every call, if a change is further back than what is held.
/// What it computed again is dropped before a save can take it.
#[test]
fn a_change_further_back_than_what_is_held_does_not_change_the_charge() {
    let charged = [u64::MAX, 3].map(|held_ticks| {
        let mut world = World::new();
        let mut session = world.saved(held_ticks);
        session.change_options(|options| options.evaluation = Evaluation::Eager);
        session.demand(&world.graph(), TICKS - 1, [NODES]).unwrap();
        session.intervene(&world.graph(), 0, 1, Some(7)).unwrap();
        world.save(ROOMY, "one", &mut session);
        session.change_options(|options| options.evaluation = Evaluation::OnDemand);
        session
            .intervene(&world.graph(), TICKS - 1, 1, Some(5))
            .unwrap();
        world.save(ROOMY, "one", &mut session);
        let mut opened = world.open(u64::MAX);
        opened.demand(&world.graph(), TICKS - 1, [NODES]).unwrap();
        assert_eq!(opened.value(TICKS - 1, NODES), Some(&25));
        let spent = opened.spent();
        [spent.logical.operations, spent.restoring.operations]
    });
    assert_eq!(charged, [[NODES, 0]; 2]);
}
/// What was asked for can be read until the next call, and a probe is one.
#[test]
fn a_probe_does_not_see_what_was_asked_for_before_it() {
    let mut world = World::new();
    let mut session = world.saved(3);
    session.demand(&world.graph(), 2, [NODES]).unwrap();
    assert_eq!(session.value(2, NODES), Some(&2020));
    session.probe(|probe| assert_eq!(probe.status(2, NODES), Some(Status::Lost)));
}
/// It was dropped after a change and before any save. Then no row says that there was a
/// result, and it has to be lost after an opening.
#[test]
fn what_was_dropped_before_a_save_is_lost_after_the_next_ones() {
    let mut world = World::new();
    let mut session = world.saved(0);
    session.change_options(|options| options.evaluation = Evaluation::Eager);
    session.intervene(&world.graph(), 2, 1, Some(7)).unwrap();
    for value in [5, 6] {
        // Each save forgets what had changed before it.
        session
            .intervene(&world.graph(), TICKS - 1, 1, Some(value))
            .unwrap();
        world.save(ROOMY, "one", &mut session);
    }
    let mut opened = world.open(0);
    opened.change_options(|options| options.held_ticks = u64::MAX);
    opened.demand(&world.graph(), 2, [NODES]).unwrap();
    assert_eq!(opened.value(2, NODES), Some(&27));
    assert_eq!(opened.spent().logical, Work::default());
    assert_eq!(opened.spent().restoring.operations, NODES);
}
/// SQLite cannot read the table of what was dropped. Every save is refused and changes
/// nothing, and opening goes on and charges for more. A recovery leaves the table out and
/// begins it anew, also beside a damaged table of refutations. Then nothing is known of any
/// session: a call pays for no less than in one that never stopped, and saves work again.
#[test]
fn a_recovery_does_without_a_table_that_cannot_be_read() {
    for damaged in [
        vec!["knotrail_dropped"],
        vec!["knotrail_dropped", "knotrail_doubt"],
        vec!["knotrail_doubt"],
    ] {
        let mut world = World::new();
        let mut live = world.saved(2);
        let graph = world.graph();
        let mut other = Session::new(Sums, &graph, Options::DEFAULT).unwrap();
        other.observe(&graph, [(1, 5)]).unwrap();
        world.save(ROOMY, "two", &mut other);
        drop(other);

        let path = world._dir.0.join("graph");
        let db = rusqlite::Connection::open(&path).unwrap();
        let ask = |sql: &str| db.query_row(sql, [], |r| r.get::<_, i64>(0)).unwrap();
        let size = ask("PRAGMA page_size");
        let page = |table: &&str| {
            ask(&format!(
                "SELECT rootpage FROM sqlite_schema WHERE name='{table}'"
            ))
        };
        let pages: Vec<i64> = damaged.iter().map(page).collect();
        assert_eq!(ask("PRAGMA wal_checkpoint(TRUNCATE)"), 0);
        drop(db);
        let mut bytes = std::fs::read(&path).unwrap();
        for page in pages {
            bytes[((page - 1) * size) as usize] ^= 0x7f;
        }
        std::fs::write(&path, bytes).unwrap();
        world.repo = Repository::open(&path, Durability::System).unwrap();
        let mut opened = world.open(2);
        opened.observe(&world.graph(), [(1, 7)]).unwrap();
        let sessions = Arc::new(Sessions::of(&mut world.repo, Plain, ROOMY).unwrap());
        let refused = sessions.save(&mut world.repo, "one", &mut opened);
        assert!(
            matches!(refused, Err(tables::Failed::File(_))),
            "{refused:?}"
        );

        let to = world._dir.0.join("recovered");
        let (repo, recovered) = Repository::recover(&path, &to).unwrap();
        world.repo = repo;
        world.store = world.repo.load(Verify::OnRead).unwrap();
        let has = |table| damaged.contains(&table);
        assert_eq!(
            (recovered.dropped_again, recovered.doubt_again),
            (has("knotrail_dropped"), has("knotrail_doubt"))
        );
        let db = rusqlite::Connection::open(&to).unwrap();
        let count =
            "SELECT count(*),count(DISTINCT owner),sum(length(content)) FROM knotrail_dropped";
        let heads = db.query_row(count, [], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)));
        assert_eq!(
            heads.unwrap(),
            (2, 2, 0),
            "one head of each that says nothing"
        );
        assert_eq!(Repository::check_file(&to).unwrap(), Vec::<String>::new());
        Repository::check_sessions(&to).unwrap();

        // A copy of it says the same.
        let copy = world._dir.0.join("copy");
        drop(world.repo.backup(&copy).unwrap());
        let db = rusqlite::Connection::open(&copy).unwrap();
        let heads = db.query_row(count, [], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)));
        assert_eq!(heads.unwrap(), (2, 2, 0), "{damaged:?}");

        let mut opened = world.open(2);
        for session in [&mut live, &mut opened] {
            session.intervene(&world.graph(), 1, 1, Some(3)).unwrap();
            session.settle(&world.graph()).unwrap();
        }
        let paid = |session: &Session<Sums>| session.spent().logical.operations;
        assert!(paid(&opened) >= paid(&live), "{damaged:?}");
        let last = TICKS - 1;
        assert_eq!(opened.value(last, NODES), live.value(last, NODES));
        world.save(ROOMY, "one", &mut opened);
        assert_eq!(world.open(2).value(last, NODES), live.value(last, NODES));
        Repository::check_sessions(&to).unwrap();
    }
}
