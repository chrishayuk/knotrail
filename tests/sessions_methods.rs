#![cfg(all(feature = "compute", feature = "sqlite"))]
//! A saved result is only used under the method that made it, and so is a graph that
//! was learned from one.
#[path = "saved/scratch.rs"]
mod scratch;

use knotrail::{
    compute::{tables::Failed, *},
    ordered2::*,
    pin, Error, Id, Pin,
};
use rusqlite::Connection;
use scratch::Scratch;
use std::sync::{
    atomic::{AtomicU64, Ordering::Relaxed},
    Arc, Mutex,
};

const NAME: &str = "main";
const ROOMY: u64 = 1 << 20;
const NEVER: u64 = u64::MAX;
const LIMITS: Options = Options {
    operations: 1 << 10,
    workers: 1,
    remembered: 0,
    ..Options::DEFAULT
};
const SOURCE: Id = 1;
/// Most tests change the method of this one.
const CHANGED: Id = 2;
/// Reads only the value of it.
const BY_VALUE: Id = 4;
/// Reads nothing of it.
const APART: Id = 5;
const EDITOR: Id = 7;
const LEARNED: Id = 9;
const AMOUNT: &str = "AMOUNT";
const BEFORE: &str = "BEFORE";
/// The editor learns when it has this value.
const LEARNS: u64 = 40;

/// Who has a method, its name and what it adds to the right number.
type Kernels = &'static [(Id, &'static str, u64)];
const PLAIN: Kernels = &[(CHANGED, "plain", 0)];
/// Gives what the plain one gives.
const SAME: Kernels = &[(CHANGED, "same", 0)];
const OFF: Kernels = &[(CHANGED, "off", 10)];
const NONE: Kernels = &[];

#[derive(Default)]
struct Works {
    kernels: Kernels,
    /// Whether the editor writes its value into the graph at every tick.
    copies: bool,
    ran: Mutex<Vec<Id>>,
    asked: AtomicU64,
}
impl Works {
    fn new(kernels: Kernels) -> Self {
        Self {
            kernels,
            ..Self::default()
        }
    }
    fn copying(kernels: Kernels) -> Self {
        Self {
            copies: true,
            ..Self::new(kernels)
        }
    }
    fn ran(&self) -> Vec<Id> {
        let mut ran = self.ran.lock().unwrap().clone();
        ran.sort_unstable();
        ran.dedup();
        ran
    }
    fn kernel(&self, id: Id) -> Option<&(Id, &'static str, u64)> {
        self.kernels.iter().find(|(of, ..)| *of == id)
    }
}
impl Methods for Works {
    fn name(&self) -> Pin {
        pin(format!("{:?}", self.kernels).as_bytes())
    }
    fn of(&self, node: &Occurrence<'_>) -> Option<Pin> {
        self.asked.fetch_add(1, Relaxed);
        self.kernel(node.id)
            .map(|(_, name, _)| pin(name.as_bytes()))
    }
}
impl Operations for Works {
    type Value = u64;
    type Error = ();
    fn version(&self) -> Pin {
        [7; 32]
    }
    fn methods(&self) -> Option<&dyn Methods> {
        (!self.kernels.is_empty()).then_some(self)
    }
    fn delay(&self, edge: &Outgoing<'_>) -> u64 {
        (edge.record.label == BEFORE).into()
    }
    fn dependence(&self, edge: &Outgoing<'_>, _: &Occurrence<'_>) -> Dependence {
        match edge.record.label {
            AMOUNT => Dependence::Value,
            _ => Dependence::History,
        }
    }
    fn identity(&self, value: &u64) -> Pin {
        pin(&value.to_le_bytes())
    }
    fn run(&self, call: Call<'_, u64>) -> Result<u64, ()> {
        self.ran.lock().unwrap().push(call.node.id);
        let inputs = call.inputs.iter().filter_map(|input| input.value());
        let more = self.kernel(call.node.id).map_or(0, |(.., more)| *more);
        Ok(call.observed.copied().unwrap_or(0) + inputs.sum::<u64>() + more)
    }
}
impl Evolve for Works {
    fn is_editor(&self, node: &Occurrence<'_>) -> bool {
        node.id == EDITOR
    }
    fn edits(&self, _: &Occurrence<'_>, value: &u64) -> Vec<Edit> {
        let body = match self.copies {
            true => Body::new("Learned", 1, &[("is", Value::Uint(*value))]),
            false => Body::new("Learned", 1, &[]),
        };
        let learns = self.copies || *value == LEARNS;
        let edit = learns.then(|| Edit::PutNode(LEARNED, body.unwrap()));
        edit.into_iter().collect()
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
/// The graph above, and one after it in which nobody has the changed one any more.
fn graphs(store: &mut Store<'_>) -> [Pin; 2] {
    let uses = [
        (CHANGED, SOURCE, "READS"),
        (3, CHANGED, "READS"),
        (BY_VALUE, CHANGED, AMOUNT),
        (APART, SOURCE, "READS"),
        (6, 3, BEFORE),
        (EDITOR, CHANGED, "READS"),
    ];
    let node = |id| Edit::PutNode(id, Body::new("Sum", 1, &[]).unwrap());
    let reads = |(id, target, label)| {
        let decl = EdgeDecl {
            id,
            target,
            port: 0,
            weight: 1.0,
            body: Body::new(label, 1, &[]).unwrap(),
        };
        Edit::SetRow(id, vec![decl])
    };
    let mut edits: Vec<Edit> = (SOURCE..=EDITOR).map(node).collect();
    edits.extend(uses.map(reads));
    let first = commit(store, &[], &edits).unwrap().admit(store).unwrap();
    let others = [3, BY_VALUE, EDITOR].map(|id| reads((id, SOURCE, "READS")));
    let mut edits = Vec::from(others);
    edits.extend([Edit::SetRow(CHANGED, vec![]), Edit::RemoveNode(CHANGED)]);
    let second = commit(store, &[first], &edits).unwrap();
    [first, second.admit(store).unwrap()]
}
struct Desk {
    scratch: Scratch,
    repo: Repository,
    store: Store<'static>,
    tips: [Pin; 2],
}
impl Desk {
    fn new() -> Self {
        let scratch = Scratch::new();
        let file = scratch.0.join("graph");
        let mut repo = Repository::create(&file, Durability::System).unwrap();
        let mut store = Store::new();
        let tips = graphs(&mut store);
        repo.compact(&store, &tips, 9).unwrap();
        Self {
            scratch,
            repo,
            store,
            tips,
        }
    }
    fn graph(&self) -> Graph<'_> {
        Graph::open(&self.store, self.tips[0]).unwrap()
    }
    fn run(&self, sql: &str) {
        let db = Connection::open(self.scratch.0.join("graph")).unwrap();
        db.execute_batch(sql).unwrap();
    }
    fn sessions(&mut self, room: u64) -> Arc<Sessions<Bytes>> {
        Arc::new(Sessions::of(&mut self.repo, Bytes, room).unwrap())
    }
    /// A session that was never saved. From the given tick on it follows the second
    /// graph.
    fn cold(&self, kernels: Kernels, ticks: u64, second: u64) -> Session<Works> {
        let mut s = Session::new(Works::new(kernels), &self.graph(), LIMITS).unwrap();
        for tick in 0..ticks {
            self.tick(&mut s, tick >= second);
        }
        s
    }
    fn tick(&self, s: &mut Session<Works>, is_second: bool) {
        let g = Graph::open(&self.store, self.tips[usize::from(is_second)]).unwrap();
        if s.revision() != g.commit() {
            s.revise_from(&g, s.ticks(), None).unwrap();
        }
        let value = 3 * s.ticks() + 1;
        s.observe(&g, [(SOURCE, value)]).unwrap();
    }
    fn open(&self, sessions: &Arc<Sessions<Bytes>>, kernels: Kernels) -> Session<Works> {
        self.open_with(sessions, kernels, LIMITS)
    }
    fn open_with(
        &self,
        sessions: &Arc<Sessions<Bytes>>,
        kernels: Kernels,
        options: Options,
    ) -> Session<Works> {
        let ops = Works::new(kernels);
        let opened = sessions.open(&self.repo, NAME, ops, &self.store, options);
        opened.unwrap().unwrap()
    }
    fn settle(&self, s: &mut Session<Works>) {
        let g = Graph::open(&self.store, s.revision()).unwrap();
        s.settle(&g).unwrap();
    }
}
#[track_caller]
fn assert_same(one: &Session<Works>, other: &Session<Works>, what: &str) {
    assert_eq!(one.ticks(), other.ticks(), "{what}");
    for tick in 0..one.ticks() {
        assert_eq!(one.revision_at(tick), other.revision_at(tick), "{what}");
        for id in SOURCE..=LEARNED {
            let of = |s: &Session<Works>| {
                let value = s.value(tick, id).copied();
                (value, s.cause(tick, id), s.provenance(tick, id))
            };
            assert_eq!(of(one), of(other), "{what}: {id} at tick {tick}");
        }
    }
}
/// Save under some methods, open under others, go on, save, and open under the first.
fn go_through(
    desk: &mut Desk,
    (saved, given): (Kernels, Kernels),
    room: u64,
    second: u64,
) -> Vec<Id> {
    let what = format!("{saved:?} then {given:?}, {room} bytes, other graph from {second}");
    let is_second = second <= 3;
    let sessions = desk.sessions(room);
    let mut s = desk.cold(saved, 3, second);
    sessions.save(&mut desk.repo, NAME, &mut s).unwrap();
    let mut other = desk.open(&sessions, given);
    desk.settle(&mut other);
    let ran = other.operations().ran();
    assert_same(&other, &desk.cold(given, 3, second), &what);
    desk.tick(&mut other, is_second);
    assert_same(&other, &desk.cold(given, 4, second), &what);
    sessions.save(&mut desk.repo, NAME, &mut other).unwrap();
    for kernels in [given, saved] {
        let mut again = desk.open(&sessions, kernels);
        desk.settle(&mut again);
        assert_same(&again, &desk.cold(kernels, 4, second), &what);
    }
    ran
}
#[test]
fn another_method_runs_its_own_operations_again_and_what_follows() {
    const BOTH: Kernels = &[(CHANGED, "plain", 0), (APART, "plain", 0)];
    const ONE: Kernels = &[(CHANGED, "plain", 0), (APART, "off", 10)];
    // Who reads the value alone runs only if that differs.
    let follows: &[Id] = &[CHANGED, 3, 6, EDITOR];
    let all: &[Id] = &[CHANGED, 3, BY_VALUE, 6, EDITOR];
    for (saved, given, ran) in [
        (PLAIN, PLAIN, &[] as &[Id]),
        (NONE, NONE, &[]),
        (PLAIN, SAME, follows),
        (PLAIN, OFF, all),
        (OFF, PLAIN, all),
        (PLAIN, NONE, follows),
        (NONE, PLAIN, follows),
        (OFF, NONE, all),
        (NONE, OFF, all),
        (BOTH, ONE, &[APART]),
        (BOTH, PLAIN, &[APART]),
    ] {
        let is = go_through(&mut Desk::new(), (saved, given), ROOMY, NEVER);
        assert_eq!(is, ran, "{saved:?} then {given:?}");
    }
}
/// The row of the one with the method can go first, and that of its reader stay.
#[test]
fn no_limit_in_bytes_brings_back_what_another_method_made() {
    for room in (0..4000).step_by(150) {
        go_through(&mut Desk::new(), (PLAIN, OFF), room, NEVER);
    }
}
#[test]
fn a_method_counts_for_one_that_was_removed_since() {
    for room in [0, 700, 1500, ROOMY] {
        for pair in [(PLAIN, OFF), (OFF, NONE), (NONE, OFF)] {
            go_through(&mut Desk::new(), pair, room, 2);
        }
    }
}
#[test]
fn lost_rows_do_not_hide_another_method() {
    for loss in [
        "DELETE FROM knotrail_placed WHERE node=2",
        "DELETE FROM knotrail_derived",
        "DELETE FROM knotrail_result WHERE number=1",
        "DELETE FROM knotrail_tick",
    ] {
        let mut desk = Desk::new();
        let sessions = desk.sessions(ROOMY);
        let mut s = desk.cold(PLAIN, 3, NEVER);
        sessions.save(&mut desk.repo, NAME, &mut s).unwrap();
        desk.run(loss);
        let mut other = desk.open(&sessions, OFF);
        desk.settle(&mut other);
        assert_same(&other, &desk.cold(OFF, 3, NEVER), loss);
    }
}
#[test]
fn a_running_session_keeps_its_method_whatever_another_one_saves() {
    let mut desk = Desk::new();
    let sessions = desk.sessions(ROOMY);
    let mut s = desk.cold(PLAIN, 3, NEVER);
    sessions.save(&mut desk.repo, NAME, &mut s).unwrap();
    let mut other = desk.open(&sessions, OFF);
    desk.settle(&mut other);
    desk.tick(&mut other, false);
    sessions.save(&mut desk.repo, NAME, &mut other).unwrap();
    assert_same(&s, &desk.cold(PLAIN, 3, NEVER), "it holds what it held");
    desk.tick(&mut s, false);
    assert_same(&s, &desk.cold(PLAIN, 4, NEVER), "one more tick");
    let refused = sessions.save(&mut desk.repo, NAME, &mut s).unwrap_err();
    assert!(matches!(
        refused,
        Failed::Store(Failure::Graph(Error::Stale))
    ));
}
/// With an index too, and whatever the methods are.
#[test]
fn opening_asks_for_the_method_of_nobody() {
    let mut desk = Desk::new();
    let sessions = desk.sessions(ROOMY);
    let mut s = desk.cold(PLAIN, 3, NEVER);
    sessions.save(&mut desk.repo, NAME, &mut s).unwrap();
    for is_indexed in [false, true] {
        if is_indexed {
            let index = DeclaredIndex::build(&Works::new(PLAIN), &desk.graph()).unwrap();
            sessions.save_index(&mut desk.repo, NAME, &index).unwrap();
            desk.store = desk.repo.load(Verify::Now).unwrap();
        }
        for (kernels, ran) in [(PLAIN, 0), (OFF, 5)] {
            let options = Options {
                evaluation: Evaluation::OnDemand,
                needs_index: is_indexed,
                ..LIMITS
            };
            let mut again = desk.open_with(&sessions, kernels, options);
            assert_eq!(again.is_indexed(), is_indexed);
            assert_eq!(again.operations().asked.load(Relaxed), 0);
            desk.settle(&mut again);
            let asked = again.operations().asked.load(Relaxed);
            assert_eq!(asked == 0, ran == 0, "{asked}");
            assert_eq!(again.operations().ran().len(), ran);
            assert_same(&again, &desk.cold(kernels, 3, NEVER), "settled");
        }
    }
}
/// What is observed at each tick. The editor has the value that it learns at tick 1.
const TOLD: [u64; 3] = [30, 40, 50];

impl Desk {
    fn learnt(&mut self, ops: Works, told: &[u64]) -> Evolution<Works> {
        let g = Graph::open(&self.store, self.tips[0]).unwrap();
        let mut e = Evolution::new(ops, &g, LIMITS).unwrap();
        for value in told {
            e.observe(&mut self.store, [(SOURCE, *value)]).unwrap();
        }
        e
    }
    fn evolve(
        &mut self,
        sessions: &Arc<Sessions<Bytes>>,
        ops: Works,
    ) -> Result<Evolution<Works>, Unopened<()>> {
        let opened = sessions.open_evolution(&self.repo, NAME, ops, &mut self.store, LIMITS);
        opened.map(Option::unwrap)
    }
    fn row(&self, sessions: &Sessions<Bytes>) -> tables::SessionRow {
        sessions.look(&self.repo, NAME).unwrap().unwrap()
    }
    fn save(&mut self, sessions: &Sessions<Bytes>, e: &mut Evolution<Works>) {
        sessions.save_evolution(&mut self.repo, NAME, e).unwrap();
    }
}
#[test]
fn an_evolution_goes_on_under_another_method_that_learns_the_same() {
    // The one that the editor reads, and the editor itself.
    const TEACHER: Kernels = &[(EDITOR, "same", 0)];
    for (saved, given) in [(PLAIN, SAME), (NONE, SAME), (SAME, NONE), (NONE, TEACHER)] {
        for room in [0, 700, 1500, ROOMY] {
            let mut desk = Desk::new();
            let what = format!("{saved:?} then {given:?}, {room} bytes");
            let sessions = desk.sessions(room);
            let mut e = desk.learnt(Works::new(saved), &TOLD);
            assert_ne!(e.session().revision_at(1), e.session().revision_at(2));
            desk.save(&sessions, &mut e);
            let mut other = desk.evolve(&sessions, Works::new(given)).unwrap();
            other.settle(&desk.store).unwrap();
            let cold = desk.learnt(Works::new(given), &TOLD);
            assert_same(other.session(), cold.session(), &what);
            other.observe(&mut desk.store, [(SOURCE, 60)]).unwrap();
            desk.save(&sessions, &mut other);
            for kernels in [given, saved] {
                let mut again = desk.evolve(&sessions, Works::new(kernels)).unwrap();
                again.settle(&desk.store).unwrap();
                let cold = desk.learnt(Works::new(kernels), &[30, 40, 50, 60]);
                assert_same(again.session(), cold.session(), &what);
            }
        }
    }
}
/// Another value in the graph from tick 1 on, or the same edit at another tick, which
/// leaves the same commit at the end.
#[test]
fn an_evolution_that_would_have_learned_otherwise_is_refused_and_stays() {
    const TEACHER: Kernels = &[(EDITOR, "off", 10)];
    type Make = fn(Kernels) -> Works;
    for (make, differs) in [(Works::copying as Make, 1), (Works::new, 1)] {
        for (saved, given) in [(PLAIN, OFF), (NONE, OFF), (NONE, TEACHER)] {
            for room in [0, ROOMY] {
                let mut desk = Desk::new();
                let sessions = desk.sessions(room);
                let mut e = desk.learnt(make(saved), &TOLD);
                desk.save(&sessions, &mut e);
                let row = desk.row(&sessions);
                let cold = desk.learnt(make(given), &TOLD);
                let at = |e: &Evolution<Works>| e.session().revision_at(differs);
                let is_same_tip = cold.session().revision() == e.session().revision();
                assert_eq!(is_same_tip, !cold.session().operations().copies);
                match desk.evolve(&sessions, make(given)).unwrap_err() {
                    Unopened::Unmade(Unmade::OtherCommit {
                        tick, logged, made, ..
                    }) => assert_eq!(
                        (tick, Some(logged), Some(made)),
                        (differs, at(&e), at(&cold))
                    ),
                    other => panic!("{other:?}"),
                }
                assert_eq!(desk.row(&sessions), row);
                let mut old = desk.evolve(&sessions, make(saved)).unwrap();
                old.settle(&desk.store).unwrap();
                assert_same(old.session(), e.session(), "under the old methods");
            }
        }
    }
}
/// The commits of the past are only in those rows, so nothing can be compared.
#[test]
fn an_evolution_that_lost_a_tick_opens_only_under_its_own_methods() {
    let mut desk = Desk::new();
    let sessions = desk.sessions(ROOMY);
    let mut e = desk.learnt(Works::new(PLAIN), &TOLD);
    desk.save(&sessions, &mut e);
    desk.run("DELETE FROM knotrail_tick WHERE tick=1");
    match desk.evolve(&sessions, Works::new(SAME)).unwrap_err() {
        Unopened::Saved(Failed::Tick(1)) => {}
        other => panic!("{other:?}"),
    }
    let mut again = desk.evolve(&sessions, Works::new(PLAIN)).unwrap();
    again.settle(&desk.store).unwrap();
    assert_same(again.session(), e.session(), "made again");
    // Saved once more, it can be opened under the others.
    desk.save(&sessions, &mut again);
    desk.evolve(&sessions, Works::new(SAME)).unwrap();
}

/// What stays open: a save does not look for a lost row of a tick that it does not need.
/// Whoever opens under other methods is told, and the own ones go on.
#[test]
fn a_lost_row_of_an_old_tick_is_named_when_other_methods_open() {
    let mut desk = Desk::new();
    let sessions = desk.sessions(ROOMY);
    let mut e = desk.learnt(Works::new(PLAIN), &TOLD);
    desk.save(&sessions, &mut e);
    desk.run("DELETE FROM knotrail_tick WHERE tick=0");
    e.observe(&mut desk.store, [(SOURCE, 60)]).unwrap();
    desk.save(&sessions, &mut e);
    let refused = desk.evolve(&sessions, Works::new(SAME)).unwrap_err();
    let is_named = matches!(refused, Unopened::Saved(Failed::Tick(0)));
    assert!(is_named, "{refused:?}");
    let mut again = desk.evolve(&sessions, Works::new(PLAIN)).unwrap();
    again.settle(&desk.store).unwrap();
    assert_same(again.session(), e.session(), "under its own methods");
}

/// Adds what makes the editor of [`Desk::late`] learn a tick later.
const SIX: Kernels = &[(CHANGED, "six", 6)];
impl Desk {
    /// An editor that reads a tick four times and the one before once. A correction
    /// of tick 1 makes it learn the same at another tick under [`SIX`], and the last
    /// commit is the same after each call.
    fn late(&mut self, kernels: Kernels) -> Evolution<Works> {
        let reads = |id: Id, label| EdgeDecl {
            id: 70 + id,
            target: CHANGED,
            port: 0,
            weight: 1.0,
            body: Body::new(label, 1, &[]).unwrap(),
        };
        let mut row: Vec<_> = (0..4).map(|id| reads(id, "READS")).collect();
        row.push(reads(4, BEFORE));
        let edit = Edit::SetRow(EDITOR, row);
        let first = commit(&self.store, &[self.tips[0]], &[edit]).unwrap();
        let first = first.admit(&mut self.store).unwrap();
        self.repo.compact(&self.store, &[first], 9).unwrap();
        let g = Graph::open(&self.store, first).unwrap();
        let mut e = Evolution::new(Works::new(kernels), &g, LIMITS).unwrap();
        for _ in 0..5 {
            e.observe(&mut self.store, [(SOURCE, 0)]).unwrap();
        }
        e.intervene(&mut self.store, 1, SOURCE, Some(10)).unwrap();
        e
    }
    /// The log with the commits in the rows of ticks, if all of these are there.
    fn log(&self) -> Log {
        let mut db = self.db();
        let log = tables::load(&db.transaction().unwrap(), &self.repo.lineage(), NAME);
        log.unwrap().unwrap()
    }
    fn make(&mut self, log: &Log, kernels: Kernels) -> Result<Evolution<Works>, Unmade<()>> {
        let (ops, store) = (Works::new(kernels), &mut self.store);
        log.evolution(ops, &Bytes, store, LIMITS, Budget::UNLIMITED)
    }
    /// Made from nothing but the entries, which name no methods.
    fn made_again(&mut self, kernels: Kernels) -> Evolution<Works> {
        let log = self.log();
        let entries = log.entries().iter();
        let entries = entries.map(|entry| (entry.as_bytes().to_vec(), entry.digest()));
        let log = Log::read(entries).unwrap();
        self.make(&log, kernels).unwrap()
    }
    fn db(&self) -> Connection {
        Connection::open(self.scratch.0.join("graph")).unwrap()
    }
    /// What the tables of sessions hold.
    fn all(&self) -> Vec<String> {
        let db = self.db();
        let tables = ["session", "log", "tick", "placed", "result", "derived"];
        let mut all = vec![];
        for table in tables {
            let sql = format!("SELECT * FROM knotrail_{table} ORDER BY 1,2,3");
            let mut rows = db.prepare(&sql).unwrap();
            let count = rows.column_count();
            let row = |r: &rusqlite::Row<'_>| {
                let columns = (0..count).map(|n| r.get::<_, rusqlite::types::Value>(n));
                Ok(format!("{:?}", columns.collect::<Result<Vec<_>, _>>()?))
            };
            all.extend(rows.query_map([], row).unwrap().map(Result::unwrap));
        }
        all
    }
    /// Through the sessions, or through the tables in a transaction of the caller.
    fn try_save(
        &mut self,
        sessions: &Sessions<Bytes>,
        e: &mut Evolution<Works>,
        is_plain: bool,
    ) -> Result<(), Failed> {
        if !is_plain {
            return sessions.save_evolution(&mut self.repo, NAME, e);
        }
        let mut db = self.db();
        let tx = db.transaction().unwrap();
        let lineage = self.repo.lineage();
        _ = tables::save(&tx, &lineage, NAME, &Bytes, e.session(), None)?;
        tx.commit().unwrap();
        Ok(())
    }
}
/// The log alone cannot tell that every tick ran on another graph. The rows can.
#[test]
fn a_save_moves_no_saved_tick_that_no_entry_explains() {
    type Told = fn(&mut Evolution<Works>, &mut Store<'static>);
    let nothing: Told = |_, _| {};
    let observed: Told = |e, store| _ = e.observe(store, [(SOURCE, 0)]).unwrap();
    // The graph of tick 2 is the first that differs. This reaches tick 3 and later.
    let too_late: Told = |e, store| _ = e.intervene(store, 2, 3, Some(1)).unwrap();
    let in_time: Told = |e, store| _ = e.intervene(store, 1, 3, Some(1)).unwrap();
    let from_the_start: Told = |e, store| {
        let first = e.session().revision_at(0).unwrap();
        _ = e.rebase(store, first).unwrap();
    };
    for is_plain in [false, true] {
        for (told, is_explained) in [
            (nothing, false),
            (observed, false),
            (too_late, false),
            (in_time, true),
            (from_the_start, true),
        ] {
            let mut desk = Desk::new();
            let sessions = desk.sessions(ROOMY);
            let mut e = desk.late(PLAIN);
            desk.save(&sessions, &mut e);
            let ran = |e: &Evolution<Works>, tick| e.session().revision_at(tick).unwrap();
            let mut other = desk.made_again(SIX);
            assert_eq!(e.session().revision(), other.session().revision());
            assert_ne!(ran(&e, 2), ran(&other, 2));
            // With the rows it is not even made, so only entries alone come to a save.
            let log = desk.log();
            match desk.make(&log, SIX).unwrap_err() {
                Unmade::OtherCommit {
                    tick, logged, made, ..
                } => assert_eq!((tick, logged, made), (2, ran(&e, 2), ran(&other, 2))),
                other => panic!("{other:?}"),
            }
            desk.make(&log, PLAIN).unwrap();
            told(&mut other, &mut desk.store);
            let before = desk.all();
            let saved = desk.try_save(&sessions, &mut other, is_plain);
            if is_explained {
                saved.unwrap();
                continue;
            }
            match saved.unwrap_err() {
                Failed::Moved { tick, saved, given } => {
                    assert_eq!((tick, saved, given), (2, ran(&e, 2), ran(&other, 2)))
                }
                other => panic!("{other:?}"),
            }
            assert!(desk.all() == before, "something was written");
            // The one that was saved goes on, and a new one has its own name.
            e.observe(&mut desk.store, [(SOURCE, 0)]).unwrap();
            desk.save(&sessions, &mut e);
            let mut fresh = desk.late(SIX);
            let saved = sessions.save_evolution(&mut desk.repo, "other", &mut fresh);
            saved.unwrap();
        }
    }
}
/// Losing a row does not get around it, and still costs only time under the methods
/// that it was saved with.
#[test]
fn a_save_under_other_methods_needs_the_rows_of_all_ticks() {
    let older = "UPDATE knotrail_tick SET (content,digest)=(SELECT content,digest FROM kept
        WHERE kept.tick=knotrail_tick.tick) WHERE tick=1";
    for is_plain in [false, true] {
        for lost in ["DELETE FROM knotrail_tick WHERE tick=2", older] {
            let mut desk = Desk::new();
            let sessions = desk.sessions(ROOMY);
            let mut e = desk.late(PLAIN);
            desk.save(&sessions, &mut e);
            desk.run("CREATE TABLE kept AS SELECT * FROM knotrail_tick");
            e.intervene(&mut desk.store, 1, 3, Some(1)).unwrap();
            desk.save(&sessions, &mut e);
            desk.run(lost);
            desk.run("DROP TABLE kept");
            let mut other = desk.made_again(SIX);
            let before = desk.all();
            let refused = desk.try_save(&sessions, &mut other, is_plain);
            let is_named = match lost == older {
                true => matches!(refused, Err(Failed::Ticks)),
                false => matches!(refused, Err(Failed::Tick(2))),
            };
            assert!(is_named, "{refused:?}");
            assert!(desk.all() == before, "something was written");
            let mut same = desk.made_again(PLAIN);
            desk.try_save(&sessions, &mut same, is_plain).unwrap();
            let again = desk.evolve(&sessions, Works::new(PLAIN)).unwrap();
            for tick in 0..5 {
                let ran = |e: &Evolution<Works>| e.session().revision_at(tick);
                assert_eq!(ran(&again), ran(&e));
            }
        }
    }
}
