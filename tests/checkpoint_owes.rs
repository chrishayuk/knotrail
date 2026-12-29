#![cfg(all(feature = "compute", feature = "sqlite"))]
//! What an opening establishes by itself stays due if it was given up before: from a verified
//! checkpoint, or because a row of a tick is lost and graphs are learned again. It is work
//! again, as in a session that never stopped, although nothing has to run for it. If an
//! operation is gone, the results of the checkpoint are the only way to go on, and are taken
//! and paid for.
#[path = "saved/scratch.rs"]
mod scratch;

use knotrail::{compute::*, ordered2::*, pin, Id, Pin};
use scratch::Scratch;
use std::{
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, Ordering::Relaxed},
        Arc,
    },
};

const TICKS: u64 = 8;
const NODES: u64 = 3;
/// It adds what it was at the tick before.
const SUM: Id = 2;
const ROOMY: u64 = 1 << 24;
const LAZY: Options = Options {
    evaluation: Evaluation::OnDemand,
    remembered: 0,
    ..Options::DEFAULT
};

/// Whether operations of the kind "Old" can still run, and whether these are other methods,
/// which make the same values.
struct Sums(Arc<AtomicBool>, bool);
impl Sums {
    fn new() -> Self {
        Self(Arc::new(AtomicBool::new(true)), false)
    }
    fn without_old() -> Self {
        Self(Arc::new(AtomicBool::new(false)), false)
    }
}
impl Methods for Sums {
    fn name(&self) -> Pin {
        [9; 32]
    }
    fn of(&self, _: &Occurrence<'_>) -> Option<Pin> {
        None
    }
}
impl Operations for Sums {
    type Value = u64;
    type Error = Id;
    fn version(&self) -> Pin {
        [1; 32]
    }
    fn methods(&self) -> Option<&dyn Methods> {
        self.1.then_some(self)
    }
    fn delay(&self, edge: &Outgoing<'_>) -> u64 {
        u64::from(edge.record.label == "BEFORE")
    }
    fn identity(&self, value: &u64) -> Pin {
        pin(&value.to_le_bytes())
    }
    fn run(&self, call: Call<'_, u64>) -> Result<u64, Id> {
        if call.node.record.label == "Old" && !self.0.load(Relaxed) {
            return Err(call.node.id);
        }
        let read = call.inputs.iter().filter_map(|input| input.value());
        Ok(read.sum::<u64>() + call.observed.unwrap_or(&call.node.id))
    }
}
impl Evolve for Sums {
    fn is_editor(&self, node: &Occurrence<'_>) -> bool {
        node.id == 1
    }
    fn edits(&self, _: &Occurrence<'_>, value: &u64) -> Vec<Edit> {
        vec![Edit::PutNode(1000 + value % 3, body("New"))]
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
fn body(kind: &str) -> Body {
    Body::new(kind, 1, &[]).unwrap()
}
fn edge(id: Id, target: Id, label: &str) -> EdgeDecl {
    EdgeDecl {
        id,
        target,
        port: 0,
        weight: 1.0,
        body: body(label),
    }
}
/// Either kind of session, on a store of its own.
enum Any {
    Session(Session<Sums>),
    Evolution(Evolution<Sums>),
}
use Any::{Evolution as Learning, Session as Fixed};
struct Desk {
    _dir: Scratch,
    file: PathBuf,
    repo: Repository,
    store: Store<'static>,
    base: Pin,
}
impl Desk {
    fn new() -> Self {
        let dir = Scratch::new();
        let file = dir.0.join("graph");
        let mut repo = Repository::create(&file, Durability::System).unwrap();
        let mut edits: Vec<_> = (1..=NODES)
            .map(|id| Edit::PutNode(id, body("Old")))
            .collect();
        edits.push(Edit::SetRow(
            SUM,
            vec![edge(101, 1, "READS"), edge(102, SUM, "BEFORE")],
        ));
        edits.push(Edit::SetRow(3, vec![edge(103, SUM, "READS")]));
        let base = commit(&Store::new(), &[], &edits).unwrap();
        repo.publish("base", &base, &[]).unwrap();
        let store = repo.load(Verify::OnRead).unwrap();
        Self {
            _dir: dir,
            file,
            repo,
            store,
            base: base.pin(),
        }
    }
    fn sessions(&mut self, room: u64) -> Arc<Sessions<Plain>> {
        Arc::new(Sessions::of(&mut self.repo, Plain, room).unwrap())
    }
    /// All ticks, settled.
    fn told(&mut self, learns: bool, held_ticks: u64) -> Any {
        let options = Options { held_ticks, ..LAZY };
        let graph = Graph::open(&self.store, self.base).unwrap();
        let mut any = match learns {
            true => Learning(Evolution::new(Sums::new(), &graph, options).unwrap()),
            false => Fixed(Session::new(Sums::new(), &graph, options).unwrap()),
        };
        for tick in 0..TICKS {
            any.observe(self, 10 * tick);
        }
        any.settle(self);
        any
    }
    /// The same with a checkpoint that counts, all of it saved.
    fn marked(&mut self, learns: bool, held_ticks: u64) -> Any {
        let sessions = self.sessions(0);
        let mut any = self.told(learns, held_ticks);
        self.save(0, &mut any);
        let (repo, store) = (&mut self.repo, &self.store);
        let receipt = match &mut any {
            Fixed(session) => {
                let graph = Graph::open(store, session.revision()).unwrap();
                let checkpoint = session.checkpoint(&graph, &Plain).unwrap();
                sessions
                    .save_checkpoint(repo, "one", session, &checkpoint)
                    .unwrap();
                let log = sessions.log(repo, "one").unwrap().unwrap();
                let entry = log.entries().last().unwrap().number();
                let free = Budget::UNLIMITED;
                log.verify_session(entry, Sums::new(), &Plain, store, LAZY, free)
            }
            Learning(evolution) => {
                let checkpoint = evolution.checkpoint(store, &Plain).unwrap();
                sessions
                    .save_evolution_checkpoint(repo, "one", evolution, &checkpoint)
                    .unwrap();
                let log = sessions.log(repo, "one").unwrap().unwrap();
                let entry = log.entries().last().unwrap().number();
                let mut fresh = repo.load(Verify::OnRead).unwrap();
                let free = Budget::UNLIMITED;
                log.verify_evolution(entry, Sums::new(), &Plain, &mut fresh, LAZY, free)
            }
        };
        let receipt = receipt.unwrap();
        assert_eq!(receipt.finding, None);
        match &mut any {
            Fixed(session) => session.admit(&receipt).unwrap(),
            Learning(evolution) => evolution.admit(&receipt).unwrap(),
        };
        self.save(0, &mut any);
        any
    }
    fn save(&mut self, room: u64, any: &mut Any) {
        let sessions = self.sessions(room);
        match any {
            Fixed(session) => sessions.save(&mut self.repo, "one", session).map(drop),
            Learning(one) => sessions
                .save_evolution(&mut self.repo, "one", one)
                .map(drop),
        }
        .unwrap();
    }
    fn open(&mut self, learns: bool, ops: Sums, held_ticks: u64) -> Any {
        let sessions = self.sessions(0);
        self.store = self.repo.load(Verify::OnRead).unwrap();
        let options = Options { held_ticks, ..LAZY };
        match learns {
            true => {
                let opened =
                    sessions.open_evolution(&self.repo, "one", ops, &mut self.store, options);
                Learning(opened.unwrap().unwrap())
            }
            false => {
                let opened = sessions.open(&self.repo, "one", ops, &self.store, options);
                Fixed(opened.unwrap().unwrap())
            }
        }
    }
    fn run(&self, sql: &str) {
        let db = rusqlite::Connection::open(&self.file).unwrap();
        db.execute_batch(sql).unwrap();
    }
    /// The same graph, but its sum is of a kind that can still run.
    fn renewed(&mut self, session: &Session<Sums>) -> Pin {
        let edits: Vec<_> = (1..=NODES)
            .map(|id| Edit::PutNode(id, body("New")))
            .collect();
        let graph = Graph::open(&self.store, session.revision()).unwrap();
        let next = commit(&self.store, &[graph.commit()], &edits).unwrap();
        self.repo.publish("base", &next, &[]).unwrap();
        next.admit(&mut self.store).unwrap()
    }
}
impl Any {
    fn session(&self) -> &Session<Sums> {
        match self {
            Fixed(session) => session,
            Learning(evolution) => evolution.session(),
        }
    }
    fn observe(&mut self, desk: &mut Desk, value: u64) {
        match self {
            Fixed(session) => {
                let graph = Graph::open(&desk.store, session.revision()).unwrap();
                session.observe(&graph, [(1, value)]).map(drop).unwrap();
            }
            Learning(one) => one
                .observe(&mut desk.store, [(1, value)])
                .map(drop)
                .unwrap(),
        }
    }
    fn settle(&mut self, desk: &Desk) {
        match self {
            Fixed(session) => {
                let graph = Graph::open(&desk.store, session.revision()).unwrap();
                session.settle(&graph).map(drop).unwrap();
            }
            Learning(one) => one.settle(&desk.store).map(drop).unwrap(),
        }
    }
    fn release(&mut self, desk: &Desk, before: u64) {
        match self {
            Fixed(session) => {
                let graph = Graph::open(&desk.store, session.revision()).unwrap();
                session.release(&graph, before).unwrap();
            }
            Learning(one) => one.release(&desk.store, before).unwrap(),
        }
    }
    fn paid(&self) -> u64 {
        self.session().spent().logical.operations
    }
    fn values(&self) -> Vec<Option<u64>> {
        let places = (0..TICKS).flat_map(|tick| (1..=NODES).map(move |id| (tick, id)));
        places
            .map(|(tick, id)| self.session().value(tick, id).copied())
            .collect()
    }
}
/// Before the checkpoint, at its last tick and all of it, with and without a limit on what is
/// held, and with and without room for rows.
#[test]
fn what_was_released_is_charged_for_although_a_checkpoint_has_it() {
    for learns in [false, true] {
        for held_ticks in [u64::MAX, 2] {
            for (room, before) in [0, ROOMY]
                .into_iter()
                .flat_map(|room| [0, TICKS - 1, TICKS].map(|before| (room, before)))
            {
                let what = format!("learns {learns} held {held_ticks} room {room} before {before}");
                let mut whole = Desk::new();
                let mut right = whole.told(learns, u64::MAX);
                right.release(&whole, before);
                right.settle(&whole);

                let mut desk = Desk::new();
                let mut one = desk.marked(learns, held_ticks);
                one.release(&desk, before);
                desk.save(room, &mut one);
                let mut opened = desk.open(learns, Sums::new(), held_ticks);
                assert!(!opened.session().owes(), "{what}");
                match &mut opened {
                    Fixed(session) => session.change_options(|o| o.held_ticks = u64::MAX),
                    Learning(one) => one.change_options(|o| o.held_ticks = u64::MAX),
                }
                opened.settle(&desk);
                assert_eq!(opened.paid(), right.paid(), "{what}");
                assert_eq!(before == 0, opened.paid() == 0, "{what}");
                // What a limit let go of before the checkpoint is not settled.
                for (now, right) in opened.values().into_iter().zip(right.values()) {
                    assert!(now.is_none() || now == right, "{what}");
                }
            }
        }
    }
}
/// The sum of the last tick was released, and nothing can make it again: its operation is
/// gone. The checkpoint has it. So a session goes on under a graph without that operation,
/// and pays for each result that it takes.
#[test]
fn a_session_goes_on_from_its_checkpoint_after_a_release_without_the_operation() {
    let charged = [0, TICKS].map(|before| {
        let mut desk = Desk::new();
        let mut one = desk.marked(false, u64::MAX);
        let last = *one.session().value(TICKS - 1, SUM).unwrap();
        one.release(&desk, before);
        desk.save(0, &mut one);
        let Fixed(mut opened) = desk.open(false, Sums::without_old(), u64::MAX) else {
            unreachable!()
        };
        let renewed = desk.renewed(&opened);
        let graph = Graph::open(&desk.store, renewed).unwrap();
        opened.revise_from(&graph, TICKS, None).unwrap();
        opened.observe(&graph, [(1, 5)]).unwrap();
        opened.demand(&graph, TICKS, [NODES]).unwrap();
        assert_eq!(opened.value(TICKS, SUM), Some(&(last + 5 + SUM)));
        opened.spent().logical.operations
    });
    // What was tried before is charged as well.
    assert!(charged[1] >= charged[0] + NODES, "{charged:?}");
}
/// A correction makes what the checkpoint has wrong. Then nothing is taken from it, neither
/// by the call that corrects nor by one after it, and the refusal changes nothing.
#[test]
fn nothing_is_taken_from_a_checkpoint_that_a_correction_made_void() {
    let mut desk = Desk::new();
    let mut one = desk.marked(false, u64::MAX);
    one.release(&desk, TICKS);
    desk.save(0, &mut one);
    let Fixed(mut opened) = desk.open(false, Sums::without_old(), u64::MAX) else {
        unreachable!()
    };
    let graph = Graph::open(&desk.store, desk.base).unwrap();
    opened.change_options(|options| options.evaluation = Evaluation::Eager);
    let refusal = opened.intervene(&graph, 3, 1, Some(77)).unwrap_err();
    assert!(matches!(refusal, Refusal::Operation { .. }), "{refusal:?}");
    assert_eq!(opened.value(TICKS - 1, SUM), None);

    opened.change_options(|options| options.evaluation = Evaluation::OnDemand);
    opened.probe(|probe| {
        probe.intervene(&graph, 3, 1, Some(77)).unwrap();
        assert!(probe.demand(&graph, TICKS - 1, [SUM]).is_err());
    });
    // Nothing of that is left, so the checkpoint still counts.
    opened.demand(&graph, TICKS - 1, [SUM]).unwrap();
    let right = one_that_never_stopped(&mut Desk::new());
    assert_eq!(opened.value(TICKS - 1, SUM), Some(&right));

    let Fixed(mut opened) = desk.open(false, Sums::without_old(), u64::MAX) else {
        unreachable!()
    };
    let graph = Graph::open(&desk.store, desk.base).unwrap();
    opened.intervene(&graph, 3, 1, Some(77)).unwrap();
    let refusal = opened.demand(&graph, TICKS - 1, [SUM]).unwrap_err();
    assert!(matches!(refusal, Refusal::Operation { .. }), "{refusal:?}");
    assert_eq!(opened.value(TICKS - 1, SUM), None);
}
const LOSE_A_TICK: &str = "DELETE FROM knotrail_tick WHERE tick=1";
/// A row of a tick is lost, so the opening learns the graphs again and runs what they need.
/// What was let go of only for want of room or by a limit is free as before.
#[test]
fn what_was_released_is_charged_for_although_graphs_were_learned_again() {
    for (held_ticks, is_marked) in [(u64::MAX, false), (2, false), (u64::MAX, true), (2, true)] {
        for (room, before) in [0, ROOMY]
            .into_iter()
            .flat_map(|room| [0, TICKS - 1, TICKS].map(|before| (room, before)))
        {
            let what = format!("held {held_ticks} marked {is_marked} room {room} before {before}");
            let mut whole = Desk::new();
            let mut right = whole.told(true, u64::MAX);
            right.release(&whole, before);
            right.settle(&whole);

            let mut desk = Desk::new();
            let mut one = match is_marked {
                true => desk.marked(true, held_ticks),
                false => desk.told(true, held_ticks),
            };
            one.release(&desk, before);
            desk.save(room, &mut one);
            desk.run(LOSE_A_TICK);
            let mut opened = desk.open(true, Sums::new(), held_ticks);
            assert!(is_marked || opened.paid() > 0, "{what}");
            assert!(!opened.session().owes(), "{what}");
            opened.settle(&desk);
            assert_eq!(opened.paid(), right.paid(), "{what}");
            for (now, right) in opened.values().into_iter().zip(right.values()) {
                assert!(now.is_none() || now == right, "{what}");
            }
        }
    }
}
/// The opening pays for what it learns again, and the next call for the rest. That is all of
/// the work once, whatever was released, and the session says that it owes.
#[test]
fn another_method_pays_for_everything_once_and_says_so() {
    for before in [0, TICKS] {
        let mut desk = Desk::new();
        let mut one = desk.told(true, u64::MAX);
        one.release(&desk, before);
        desk.save(ROOMY, &mut one);
        let mut other = Sums::new();
        other.1 = true;
        let mut opened = desk.open(true, other, u64::MAX);
        let learned = opened.paid();
        assert!(opened.session().owes());
        opened.settle(&desk);

        let mut whole = Desk::new();
        let mut right = whole.told(true, u64::MAX);
        right.release(&whole, TICKS);
        right.settle(&whole);
        assert_eq!(learned + opened.paid(), right.paid(), "before {before}");
    }
}
/// The version before writes no list. If nothing was dropped for want of room, whatever has
/// no row was in doubt.
#[test]
fn a_file_of_the_version_before_is_charged_in_full() {
    // With no room v0.9.0 drops results if anything holds, and those are free there.
    for (room, before) in [(ROOMY, 0), (ROOMY, TICKS - 2), (ROOMY, TICKS), (0, TICKS)] {
        let mut desk = Desk::new();
        let mut one = desk.told(true, u64::MAX);
        one.release(&desk, before);
        desk.save(room, &mut one);
        desk.run(LOSE_A_TICK);
        desk.run("DROP TABLE IF EXISTS knotrail_dropped; DROP TABLE IF EXISTS knotrail_doubt");
        let mut opened = desk.open(true, Sums::new(), u64::MAX);
        let learned = opened.paid();
        assert!(!opened.session().owes());
        opened.settle(&desk);
        let mut whole = Desk::new();
        let mut right = whole.told(true, u64::MAX);
        right.release(&whole, before);
        right.settle(&whole);
        assert!(learned > 0);
        assert_eq!(opened.paid(), right.paid(), "room {room} before {before}");
    }
}
/// The list was lost once, so what has no row is owed, and a new list says that. It stays so
/// for what the next opening learns again.
#[test]
fn what_is_owed_stays_owed_although_graphs_were_learned_again() {
    let mut desk = Desk::new();
    let mut one = desk.told(true, u64::MAX);
    one.release(&desk, TICKS - 2);
    desk.save(0, &mut one);
    desk.run("DELETE FROM knotrail_dropped");
    let mut opened = desk.open(true, Sums::new(), u64::MAX);
    assert!(opened.session().owes());
    desk.save(0, &mut opened);
    desk.run(LOSE_A_TICK);
    let mut opened = desk.open(true, Sums::new(), u64::MAX);
    assert!(opened.paid() > 0 && opened.session().owes());
    opened.settle(&desk);
    // Nobody can tell what was released, so all of it is due.
    one.release(&desk, TICKS);
    one.settle(&desk);
    assert_eq!(opened.paid(), one.paid());
}
/// Occurrences are learned on the way, and are in no graph before. Files with a list, files
/// without one that need none, and those of the version before.
#[test]
fn random_histories_with_a_lost_tick_are_charged_as_one_that_never_stopped() {
    for seed in 0..60u64 {
        let mut state = seed + 1;
        let mut next = |below: u64| {
            state = state
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (state >> 33) % below
        };
        let is_old = seed % 3 == 0;
        let room = if is_old { ROOMY } else { next(2) * ROOMY };
        let held_ticks = if is_old {
            u64::MAX
        } else {
            [u64::MAX, 2][next(2) as usize]
        };
        let (mut desk, mut whole) = (Desk::new(), Desk::new());
        let mut one = desk.told(true, held_ticks);
        let mut right = whole.told(true, u64::MAX);
        for _ in 0..next(6) {
            let (what, tick, value) = (next(4), next(TICKS), next(100));
            for (any, desk) in [(&mut one, &mut desk), (&mut right, &mut whole)] {
                match what {
                    0 => any.observe(desk, value),
                    1 => any.release(desk, tick + 1),
                    2 => any.settle(desk),
                    _ => {
                        let Learning(evolution) = any else {
                            unreachable!()
                        };
                        let told = evolution.intervene(&mut desk.store, tick, 1, Some(value));
                        told.unwrap();
                    }
                }
            }
        }
        desk.save(room, &mut one);
        desk.run(&LOSE_A_TICK.replace("=1", &format!("={}", next(TICKS))));
        if is_old {
            desk.run("DROP TABLE IF EXISTS knotrail_dropped; DROP TABLE IF EXISTS knotrail_doubt");
        }
        let mut opened = desk.open(true, Sums::new(), u64::MAX);
        opened.settle(&desk);
        right.settle(&whole);
        assert_eq!(opened.paid(), right.paid(), "seed {seed}");
        assert_eq!(opened.values(), right.values(), "seed {seed}");
    }
}
fn one_that_never_stopped(desk: &mut Desk) -> u64 {
    let any = desk.told(false, u64::MAX);
    *any.session().value(TICKS - 1, SUM).unwrap()
}
/// The row of a tick is lost, so the graphs are learned again from the checkpoint. That needs
/// what was released, and opens also without the operation.
#[test]
fn an_evolution_opens_from_its_checkpoint_after_a_release() {
    for ops in [Sums::new, Sums::without_old] {
        let mut desk = Desk::new();
        let mut one = desk.marked(true, u64::MAX);
        let last = one.session().value(TICKS - 1, SUM).copied();
        one.release(&desk, TICKS);
        desk.save(0, &mut one);
        desk.run("DELETE FROM knotrail_tick WHERE tick=0");
        let mut opened = desk.open(true, ops(), u64::MAX);
        assert_eq!(opened.session().revision(), one.session().revision());
        let Learning(evolution) = &mut opened else {
            unreachable!()
        };
        evolution.demand(&desk.store, TICKS - 1, [SUM]).unwrap();
        assert_eq!(opened.session().value(TICKS - 1, SUM).copied(), last);
        assert!(opened.paid() >= NODES, "{}", opened.paid());
    }
}
