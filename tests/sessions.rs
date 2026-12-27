#![cfg(all(feature = "compute", feature = "sqlite"))]
//! What is saved with a graph, what may be lost of it, and what is refused.
#[allow(dead_code)]
mod saved;
#[path = "saved/scratch.rs"]
mod scratch;

use knotrail::{
    compute::{
        tables::{self, Failed},
        Codec, DeclaredIndex, Evaluation, Evolution, ExecutionContract, Options, Refusal, Session,
        Sessions, Unmade, Unopened, Unread,
    },
    ordered2::{commit, Body, Commit, Durability, Edit, Failure, Graph, Repository, Store, Verify},
    pin, Error, Pin,
};
use rusqlite::{Connection, TransactionBehavior};
use saved::{graph, live, observed, Bytes, Sums, LIMITS, NODES};
use scratch::Scratch;
use std::sync::{
    atomic::{AtomicU64, Ordering},
    Arc,
};
use std::{thread, time::Duration};

const NAME: &str = "main";
const OTHER: &str = "other";
const ROOMY: u64 = 1 << 20;
const ON_DEMAND: Options = Options {
    evaluation: Evaluation::OnDemand,
    ..LIMITS
};

struct Desk {
    scratch: Scratch,
    repo: Repository,
    store: Store<'static>,
    tip: Pin,
}
impl Desk {
    /// The graph of the other tests, published.
    fn new() -> Self {
        let scratch = Scratch::new();
        let file = scratch.0.join("graph");
        let mut repo = Repository::create(&file, Durability::System).unwrap();
        let mut store = Store::new();
        let tip = graph(&mut store);
        // No branch has it, so that a branch can be made with a session.
        repo.compact(&store, &[tip], 9).unwrap();
        Self {
            scratch,
            repo,
            store,
            tip,
        }
    }
    fn sessions(&mut self, room: u64) -> Arc<Sessions<Bytes>> {
        Arc::new(Sessions::of(&mut self.repo, Bytes, room).unwrap())
    }
    fn graph(&self) -> Graph<'_> {
        Graph::open(&self.store, self.tip).unwrap()
    }
    fn db(&self) -> Connection {
        Connection::open(self.scratch.0.join("graph")).unwrap()
    }
    fn run(&self, sql: &str) -> usize {
        self.db().execute(sql, []).unwrap()
    }
    fn count(&self, sql: &str) -> i64 {
        self.db().query_row(sql, [], |r| r.get(0)).unwrap()
    }
    fn audit(&self) -> Result<(), Failed> {
        self.audit_of(NAME)
    }
    fn audit_of(&self, name: &str) -> Result<(), Failed> {
        let mut db = self.db();
        let tx = db.transaction().unwrap();
        tables::audit(&tx, &self.repo.lineage(), name)
    }
    fn open(&self, sessions: &Arc<Sessions<Bytes>>, options: Options) -> Session<Sums> {
        let opened = sessions.open(&self.repo, NAME, Sums, &self.store, options);
        opened.unwrap().unwrap()
    }
}
/// How many places have a result that is known to hold.
fn settled(s: &Session<Sums>) -> usize {
    let places = (0..s.ticks()).flat_map(|t| (1..=NODES).map(move |n| (t, n)));
    places.filter(|(t, n)| s.value(*t, *n).is_some()).count()
}
#[test]
fn a_session_goes_on_with_every_result_and_runs_nothing() {
    let mut desk = Desk::new();
    let sessions = desk.sessions(ROOMY);
    let mut s = observed(&desk.graph(), [1, 2, 3]);
    let none = sessions.open(&desk.repo, NAME, Sums, &desk.store, LIMITS);
    assert!(none.unwrap().is_none());
    sessions.save(&mut desk.repo, NAME, &mut s).unwrap();
    let written = sessions.written();
    assert_eq!((written.entries, written.results), (4, 3 * NODES));
    desk.audit().unwrap();

    let sessions = desk.sessions(ROOMY);
    let mut again = desk.open(&sessions, LIMITS);
    assert_eq!(live(&again), live(&s));
    let g = desk.graph();
    assert!(again.settle(&g).unwrap().events().next().is_none());
    again.observe(&g, [(1, 5)]).unwrap();
    s.observe(&g, [(1, 5)]).unwrap();
    assert_eq!(live(&again), live(&s));
    assert_eq!(again.spent(), s.spent());
}
/// Everybody here reads itself one tick back. Nothing else tells the next tick
/// that it has to look at them.
#[test]
fn who_reads_an_earlier_tick_is_looked_at_after_opening() {
    for is_indexed in [false, true] {
        let mut desk = Desk::new();
        let index = is_indexed.then(|| {
            let index = DeclaredIndex::build(&Sums, &desk.graph()).unwrap();
            index.admit(&mut desk.store).unwrap()
        });
        let options = Options { index, ..LIMITS };
        let sessions = desk.sessions(ROOMY);
        let mut s = observed(&desk.graph(), [1, 2]);
        sessions.save(&mut desk.repo, NAME, &mut s).unwrap();
        let mut again = desk.open(&sessions, options);
        assert_eq!(again.is_indexed(), is_indexed);
        let g = desk.graph();
        again.observe(&g, []).unwrap();
        let mut cold = observed(&g, [1, 2]);
        cold.observe(&g, []).unwrap();
        assert_eq!(live(&again), live(&cold));
        assert_ne!(cold.value(1, NODES), cold.value(2, NODES));
    }
}
/// It is found without being named, a compaction keeps it, and opening does
/// without a lost one.
#[test]
fn losing_the_index_of_a_session_only_costs_time() {
    let mut desk = Desk::new();
    let sessions = desk.sessions(ROOMY);
    let index = DeclaredIndex::build(&Sums, &desk.graph()).unwrap();
    let missing = sessions.save_index(&mut desk.repo, NAME, &index);
    assert!(missing.is_err(), "there is no such session");
    let mut s = observed(&desk.graph(), [1, 2]);
    sessions.save(&mut desk.repo, NAME, &mut s).unwrap();
    sessions.save_index(&mut desk.repo, NAME, &index).unwrap();
    // A later save keeps the name of it.
    s.observe(&desk.graph(), [(1, 3)]).unwrap();
    sessions.save(&mut desk.repo, NAME, &mut s).unwrap();
    desk.repo.compact(&desk.store, &[], 9).unwrap();

    let needs = Options {
        needs_index: true,
        ..LIMITS
    };
    // The store of the test never had it.
    let lost = sessions.open(&desk.repo, NAME, Sums, &desk.store, needs.clone());
    assert!(lost.is_err());
    let without = desk.open(&sessions, LIMITS);
    assert!(!without.is_indexed());
    assert_eq!(live(&without), live(&s));

    desk.store = desk.repo.load(Verify::Now).unwrap();
    let with = desk.open(&sessions, needs);
    assert!(with.is_indexed());
    assert_eq!(live(&with), live(&s));
}
/// Without this a result that a correction put in doubt would hold again.
#[test]
fn what_a_save_puts_in_doubt_is_closed_with_it() {
    let mut desk = Desk::new();
    let sessions = desk.sessions(ROOMY);
    let mut s = observed(&desk.graph(), [1, 2, 3]);
    sessions.save(&mut desk.repo, NAME, &mut s).unwrap();
    s.change_options(|o| o.evaluation = Evaluation::OnDemand);
    s.intervene(&desk.graph(), 1, 2, Some(9)).unwrap();
    let known = settled(&s);
    assert!(known < 3 * NODES as usize);
    sessions.save(&mut desk.repo, NAME, &mut s).unwrap();
    desk.audit().unwrap();
    let mut again = desk.open(&sessions, LIMITS);
    assert_eq!(settled(&again), known);
    let g = desk.graph();
    again.settle(&g).unwrap();
    s.settle(&g).unwrap();
    assert_eq!(live(&again), live(&s));
    // Whoever saves only the log closes the rows too.
    let mut again = desk.open(&sessions, ON_DEMAND);
    again.intervene(&g, 0, 1, Some(4)).unwrap();
    let known = settled(&again);
    let mut db = desk.db();
    let tx = db.transaction().unwrap();
    let lineage = desk.repo.lineage();
    let saved = tables::save(&tx, &lineage, NAME, &Bytes, &again, None).unwrap();
    tx.commit().unwrap();
    again.hand_over(saved).unwrap();
    assert_eq!(settled(&desk.open(&sessions, LIMITS)), known);
}
#[test]
fn a_damaged_row_or_result_is_never_used_and_a_lost_one_is_no_damage() {
    let place = "WHERE node=3 AND first=1";
    let result = "number=(SELECT result FROM knotrail_placed WHERE node=3 AND first=1)";
    let damages = [
        (format!("UPDATE knotrail_placed SET result=(SELECT result FROM knotrail_placed WHERE node=4 AND first=1) {place}"), true),
        (format!("UPDATE knotrail_placed SET until=9 {place}"), true),
        (format!("UPDATE knotrail_placed SET first=7 {place}"), true),
        (format!("UPDATE knotrail_placed SET provenance=zeroblob(32) {place}"), true),
        (format!("UPDATE knotrail_placed SET node=9 {place}"), true),
        (format!("UPDATE knotrail_result SET value=x'0100000000000000' WHERE {result}"), true),
        (format!("UPDATE knotrail_result SET identity=zeroblob(32) WHERE {result}"), true),
        (format!("UPDATE knotrail_result SET kind=1 WHERE {result}"), true),
        (format!("DELETE FROM knotrail_placed {place}"), false),
        (format!("DELETE FROM knotrail_result WHERE {result}"), false),
    ];
    for (damage, is_damaged) in damages {
        let mut desk = Desk::new();
        let sessions = desk.sessions(ROOMY);
        let mut s = observed(&desk.graph(), [1, 2, 3]);
        sessions.save(&mut desk.repo, NAME, &mut s).unwrap();
        assert_eq!(desk.run(&damage), 1, "{damage}");
        assert!(desk.audit().is_err(), "{damage}");
        let sessions = desk.sessions(ROOMY);
        let mut again = desk.open(&sessions, LIMITS);
        assert_eq!(sessions.rejected() > 0, is_damaged, "{damage}");
        assert!(settled(&again) < 3 * NODES as usize, "{damage}");
        let g = desk.graph();
        again.settle(&g).unwrap();
        assert_eq!(live(&again), live(&s), "{damage}");
        (0..3).for_each(|t| assert_eq!(again.value(t, 3), s.value(t, 3)));
        // The next save puts it right.
        sessions.save(&mut desk.repo, NAME, &mut again).unwrap();
        let sessions = desk.sessions(ROOMY);
        let again = desk.open(&sessions, LIMITS);
        assert_eq!(sessions.rejected(), 0, "{damage}");
        assert_eq!(live(&again), live(&s), "{damage}");
    }
}
fn is_stale(outcome: Result<(), Failed>) -> bool {
    matches!(outcome, Err(Failed::Store(Failure::Graph(Error::Stale))))
}
#[test]
fn a_session_that_somebody_else_saved_since_is_refused() {
    let mut desk = Desk::new();
    let sessions = desk.sessions(ROOMY);
    let mut s = observed(&desk.graph(), [1, 2]);
    sessions.save(&mut desk.repo, NAME, &mut s).unwrap();
    let mut other = desk.open(&sessions, LIMITS);
    other.observe(&desk.graph(), [(1, 7)]).unwrap();
    sessions.save(&mut desk.repo, NAME, &mut other).unwrap();
    s.observe(&desk.graph(), [(1, 8)]).unwrap();
    assert!(is_stale(sessions.save(&mut desk.repo, NAME, &mut s)));
    // Nor can another one take the name.
    let mut new = observed(&desk.graph(), [1, 2]);
    assert!(is_stale(sessions.save(&mut desk.repo, NAME, &mut new)));
    assert_eq!(live(&desk.open(&sessions, LIMITS)), live(&other));
    desk.audit().unwrap();
}
/// Both opened the same log. One settles and saves, and the other had left the
/// same places in doubt. Then it adds a tick, at which the rows of the first would
/// speak for whoever reads the tick before.
#[test]
fn rows_of_another_one_with_the_same_log_do_not_speak_for_later_ticks() {
    let mut desk = Desk::new();
    let sessions = desk.sessions(ROOMY);
    let g_tip = desk.tip;
    let mut first = observed(&desk.graph(), [1, 2]);
    first.change_options(|o| o.evaluation = Evaluation::OnDemand);
    first.intervene(&desk.graph(), 0, 1, Some(5)).unwrap();
    sessions.save(&mut desk.repo, NAME, &mut first).unwrap();
    let mut one = desk.open(&sessions, LIMITS);
    let mut other = desk.open(&sessions, ON_DEMAND);
    one.settle(&desk.graph()).unwrap();
    sessions.save(&mut desk.repo, NAME, &mut one).unwrap();
    other.observe(&desk.graph(), []).unwrap();
    sessions.save(&mut desk.repo, NAME, &mut other).unwrap();
    let mut again = desk.open(&sessions, LIMITS);
    let g = Graph::open(&desk.store, g_tip).unwrap();
    again.settle(&g).unwrap();
    one.observe(&g, []).unwrap();
    assert_eq!(live(&again), live(&one));
}
fn wider(store: &Store<'_>, tip: Pin) -> Commit {
    let edit = Edit::PutNode(NODES + 1, Body::new("Sum", 1, &[]).unwrap());
    commit(store, &[tip], &[edit]).unwrap()
}
#[test]
fn a_session_names_only_commits_that_are_there() {
    let mut desk = Desk::new();
    let sessions = desk.sessions(ROOMY);
    let next = wider(&desk.store, desk.tip);
    let to = next.clone().admit(&mut desk.store).unwrap();
    let mut s = observed(&desk.graph(), [1, 2]);
    s.revise_from(&Graph::open(&desk.store, to).unwrap(), 1, None)
        .unwrap();
    let missing = sessions.save(&mut desk.repo, NAME, &mut s);
    let Err(refused) = missing else {
        panic!("it names a commit that is not there");
    };
    assert!(matches!(refused, Failed::Unpublished(pin) if pin == to));
    let hex: String = to.iter().map(|byte| format!("{byte:02x}")).collect();
    let told = refused.to_string();
    assert!(told.contains(&hex) && told.contains("Publish it"), "{told}");
    // Nothing was written, and the session goes on.
    assert_eq!(desk.count("SELECT count(*) FROM knotrail_session"), 0);
    assert_eq!(desk.count("SELECT count(*) FROM knotrail_log"), 0);
    assert_eq!(s.unsaved(), 3);
    s.observe(&Graph::open(&desk.store, to).unwrap(), [(1, 3)])
        .unwrap();
    assert_eq!(s.unsaved(), 4);
    desk.repo.branch_at("graph", desk.tip, &desk.store).unwrap();
    desk.repo.publish("graph", &next, &[]).unwrap();
    sessions.save(&mut desk.repo, NAME, &mut s).unwrap();
    let again = desk.open(&sessions, LIMITS);
    assert_eq!(live(&again), live(&s));
    assert_eq!(
        (again.revision_at(0), again.revision_at(1)),
        (Some(desk.tip), Some(to))
    );
}
/// A head never moves without the session that rests on it, nor the other way
/// round, and what an evolution learned is there with both.
#[test]
fn a_branch_moves_with_the_session_or_not_at_all() {
    let mut desk = Desk::new();
    let sessions = desk.sessions(ROOMY);
    let mut e = Evolution::new(Sums, &desk.graph(), LIMITS).unwrap();
    let save = |sessions: &Sessions<Bytes>, desk: &mut Desk, e: &mut Evolution<Sums>| {
        sessions.save_evolution_on(&mut desk.repo, NAME, Some("learned"), e)
    };
    save(&sessions, &mut desk, &mut e).unwrap();
    assert_eq!(desk.repo.head("learned").unwrap(), Some(desk.tip));
    e.observe(&mut desk.store, [(1, 3)]).unwrap();
    let learned = e.session().revision();
    assert_ne!(learned, desk.tip);

    // Refused at the very end, when all of it was written.
    let tight = Sessions::of(&mut desk.repo, Bytes, ROOMY).unwrap();
    let refused = save(&tight.with_most_written(200), &mut desk, &mut e);
    let is_limit = matches!(refused, Err(Failed::Store(Failure::Graph(Error::Limit))));
    assert!(is_limit);
    assert_eq!(desk.repo.head("learned").unwrap(), Some(desk.tip));
    let fresh = desk.repo.load(Verify::Now).unwrap();
    assert!(Graph::open(&fresh, learned).is_err());

    save(&sessions, &mut desk, &mut e).unwrap();
    assert_eq!(desk.repo.head("learned").unwrap(), Some(learned));
    assert_eq!(desk.repo.commits("learned").unwrap(), Some(2));
    desk.repo.check_heads(&desk.store, 99).unwrap();
    let row = {
        let mut db = desk.db();
        let tx = db.transaction().unwrap();
        tables::look(&tx, &desk.repo.lineage(), NAME).unwrap()
    };
    let row = row.unwrap();
    assert_eq!(
        (row.commit, row.branch.as_deref()),
        (learned, Some("learned"))
    );

    // Somebody moved the branch elsewhere: neither is written.
    desk.repo
        .publish("learned", &wider(&desk.store, learned), &[])
        .unwrap();
    e.observe(&mut desk.store, [(1, 4)]).unwrap();
    e.rebase(&mut desk.store, desk.tip).unwrap();
    assert!(is_stale(save(&sessions, &mut desk, &mut e)));
    let mut fresh = desk.repo.load(Verify::Now).unwrap();
    let again = sessions.open_evolution(&desk.repo, NAME, Sums, &mut fresh, LIMITS);
    assert_eq!(again.unwrap().unwrap().session().ticks(), 1);
}
#[test]
fn compaction_keeps_what_a_session_names() {
    let mut desk = Desk::new();
    let sessions = desk.sessions(ROOMY);
    let mut e = Evolution::new(Sums, &desk.graph(), LIMITS).unwrap();
    for value in [1, 2, 3] {
        e.observe(&mut desk.store, [(1, value)]).unwrap();
    }
    sessions
        .save_evolution(&mut desk.repo, NAME, &mut e)
        .unwrap();
    desk.repo.compact(&desk.store, &[], 99).unwrap();
    let mut fresh = desk.repo.load(Verify::Now).unwrap();
    let again = sessions.open_evolution(&desk.repo, NAME, Sums, &mut fresh, LIMITS);
    let again = again.unwrap().unwrap();
    assert_eq!(live(again.session()), live(e.session()));
    assert_eq!(again.session().spent().physical.operations, 0);
}
/// The commits of a session are in its log. Those of an evolution are only in the
/// rows of its ticks, so nothing is dropped unless these can be trusted.
#[test]
fn compaction_drops_nothing_because_of_a_wrong_row() {
    let whole = "content=(SELECT content FROM knotrail_tick t WHERE t.tick=1 AND t.session=";
    for damage in [
        "DELETE FROM knotrail_tick WHERE tick=2".to_string(),
        "UPDATE knotrail_tick SET content=zeroblob(48) WHERE tick=2".into(),
        "UPDATE knotrail_tick SET content=zeroblob(9) WHERE tick=2".into(),
        // That of another tick.
        format!("UPDATE knotrail_tick SET {whole}knotrail_tick.session) WHERE tick=2"),
        // As it was before the last save, with a right digest.
        "UPDATE knotrail_tick SET content=k.content,digest=k.digest
         FROM kept k WHERE k.session=knotrail_tick.session AND k.tick=knotrail_tick.tick"
            .into(),
    ] {
        let mut desk = Desk::new();
        let sessions = desk.sessions(ROOMY);
        let next = wider(&desk.store, desk.tip);
        desk.repo.branch_at("main", desk.tip, &desk.store).unwrap();
        desk.repo.publish("main", &next, &[]).unwrap();
        let to = next.admit(&mut desk.store).unwrap();
        let mut s = observed(&desk.graph(), [1, 2, 3]);
        let mut e = Evolution::new(Sums, &desk.graph(), LIMITS).unwrap();
        for value in [1, 2, 3] {
            e.observe(&mut desk.store, [(1, value)]).unwrap();
        }
        let save = |desk: &mut Desk, s: &mut _, e: &mut _| {
            sessions.save(&mut desk.repo, NAME, s).unwrap();
            sessions.save_evolution(&mut desk.repo, OTHER, e).unwrap();
        };
        save(&mut desk, &mut s, &mut e);
        desk.run("CREATE TABLE kept AS SELECT * FROM knotrail_tick");
        let moved = Graph::open(&desk.store, to).unwrap();
        s.revise_from(&moved, 1, None).unwrap();
        e.intervene(&mut desk.store, 1, 2, Some(7)).unwrap();
        save(&mut desk, &mut s, &mut e);
        assert!(desk.run(&damage) >= 2);

        let store = desk.repo.load(Verify::Now).unwrap();
        let before = desk.repo.commits("main").unwrap();
        let refused = desk.repo.compact(&store, &[], 1 << 20);
        let Err(Failure::Unnamed { session, .. }) = refused else {
            panic!("{damage}: {refused:?}");
        };
        assert_eq!(session, OTHER, "{damage}");
        assert_eq!(desk.repo.commits("main").unwrap(), before);
        // Whoever opens and saves it makes the rows again.
        let mut store = desk.repo.load(Verify::Now).unwrap();
        let again = sessions.open_evolution(&desk.repo, OTHER, Sums, &mut store, LIMITS);
        let mut again = again.unwrap().unwrap();
        sessions
            .save_evolution(&mut desk.repo, OTHER, &mut again)
            .unwrap();
        desk.audit_of(OTHER).unwrap();
        desk.repo.compact(&store, &[], 1 << 20).unwrap();
        let mut fresh = desk.repo.load(Verify::Now).unwrap();
        let one = sessions.open(&desk.repo, NAME, Sums, &fresh, LIMITS);
        assert_eq!(live(&one.unwrap().unwrap()), live(&s), "{damage}");
        let other = sessions.open_evolution(&desk.repo, OTHER, Sums, &mut fresh, LIMITS);
        let mut other = other.unwrap().unwrap();
        other.settle(&fresh).unwrap();
        e.settle(&desk.store).unwrap();
        assert_eq!(live(other.session()), live(e.session()), "{damage}");
    }
}
/// Whoever is asked to stop at any moment gets that answer and nothing else.
#[test]
fn opening_can_be_stopped_before_anything_is_read() {
    let mut desk = Desk::new();
    let sessions = desk.sessions(ROOMY);
    let mut s = observed(&desk.graph(), [1; 20]);
    sessions.save(&mut desk.repo, NAME, &mut s).unwrap();
    let rows = desk.count("SELECT count(*) FROM knotrail_placed") as u64;
    let asked = Arc::new(AtomicU64::new(0));
    let open = |desk: &Desk, most: u64| {
        let count = asked.clone();
        count.store(0, Ordering::Relaxed);
        let mut options = LIMITS;
        options.budget.stop = Some(Arc::new(move || {
            count.fetch_add(1, Ordering::Relaxed) >= most
        }));
        let opened = sessions.open(&desk.repo, NAME, Sums, &desk.store, options);
        (opened.map(|_| ()), asked.load(Ordering::Relaxed))
    };
    let (opened, all) = open(&desk, u64::MAX);
    opened.unwrap();
    // Each tick, each entry and each row of a result.
    assert!(all > 20 + 21 + rows, "{all} {rows}");
    for most in 0..all {
        let (opened, asked) = open(&desk, most);
        let is_stopped = matches!(opened, Err(Unopened::Refused(Refusal::Stopped)));
        assert!(
            is_stopped && asked == most + 1,
            "{most} of {all}: {opened:?}"
        );
    }
    // It was not even looked at.
    desk.run("UPDATE knotrail_session SET digest=zeroblob(32)");
    let (opened, _) = open(&desk, 0);
    assert!(matches!(opened, Err(Unopened::Refused(Refusal::Stopped))));
}
/// Somebody else moves the session to a branch while a save waits for its turn. That
/// save names no branch, so it leaves this one.
#[test]
fn a_save_without_a_branch_keeps_the_one_that_is_there_when_it_writes() {
    let mut desk = Desk::new();
    let sessions = desk.sessions(ROOMY);
    let mut s = observed(&desk.graph(), [1, 2]);
    sessions.save(&mut desk.repo, NAME, &mut s).unwrap();
    let lineage = desk.repo.lineage();
    let mut db = desk.db();
    let twin = desk.open(&sessions, LIMITS);
    let tx = db
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .unwrap();
    thread::scope(|scope| {
        let saves = scope.spawn(|| sessions.save(&mut desk.repo, NAME, &mut s));
        // It has read by now whatever it reads before it writes.
        thread::sleep(Duration::from_millis(400));
        _ = tables::save(&tx, &lineage, NAME, &Bytes, &twin, Some("moved")).unwrap();
        tx.commit().unwrap();
        saves.join().unwrap().unwrap();
    });
    let tx = db.transaction().unwrap();
    let row = tables::look(&tx, &lineage, NAME).unwrap().unwrap();
    assert_eq!(row.branch.as_deref(), Some("moved"));
}
/// That says nothing against it.
#[test]
fn a_result_that_cannot_be_read_now_is_not_counted_as_damaged() {
    let mut desk = Desk::new();
    let sessions = desk.sessions(ROOMY);
    let mut s = observed(&desk.graph(), [1, 2]);
    sessions.save(&mut desk.repo, NAME, &mut s).unwrap();
    desk.run("DELETE FROM knotrail_placed");
    let mut again = desk.open(&sessions, LIMITS);
    desk.db()
        .execute_batch("ALTER TABLE knotrail_result RENAME TO away")
        .unwrap();
    again.settle(&desk.graph()).unwrap();
    assert_eq!(live(&again), live(&s));
    assert_eq!(sessions.rejected(), 0);
}
/// A later version can write another format of a session or another kind of entry,
/// and name a feature that whoever reads has to know. This one says which it is, and
/// no compaction drops what such a session needs.
#[test]
fn what_a_later_version_writes_is_refused_by_name() {
    let mut desk = Desk::new();
    let sessions = desk.sessions(ROOMY);
    let mut s = observed(&desk.graph(), [1, 2]);
    sessions.save(&mut desk.repo, NAME, &mut s).unwrap();
    let whole = desk.repo.load(Verify::Now).unwrap();
    let refused = |desk: &mut Desk| {
        let opened = sessions.open(&desk.repo, NAME, Sums, &desk.store, LIMITS);
        let compacted = desk.repo.compact(&whole, &[], 1 << 20);
        assert!(matches!(compacted, Err(Failure::Unnamed { session, .. }) if session == NAME));
        let Err(Unopened::Saved(failed)) = opened.map(|_| ()) else {
            panic!("it was opened");
        };
        failed
    };
    desk.run("UPDATE knotrail_session SET format=5");
    let failed = refused(&mut desk);
    assert!(matches!(failed, Failed::Format(5)));
    assert!(failed.to_string().contains("format 5"));
    desk.run("UPDATE knotrail_session SET format=4");

    let db = desk.db();
    let read = |r: &rusqlite::Row<'_>| Ok((r.get(0)?, r.get(1)?));
    let entry = "SELECT entry,digest FROM knotrail_log WHERE number=?1";
    let (_, before): (Vec<u8>, Pin) = db.query_row(entry, [1], read).unwrap();
    let (mut bytes, _): (Vec<u8>, Pin) = db.query_row(entry, [2], read).unwrap();
    bytes[8] = 13;
    let digest = pin(&[&b"knotrail.log.4"[..], &before, &bytes].concat());
    let set = "UPDATE knotrail_log SET entry=?1,digest=?2 WHERE number=2";
    db.execute(set, rusqlite::params![bytes, digest]).unwrap();
    let failed = refused(&mut desk);
    let expected = Unread::Unknown { entry: 2, kind: 13 };
    assert!(matches!(&failed, Failed::Unread(unread) if *unread == expected));
    assert!(failed.to_string().contains("kind 13"));

    let feature = "INSERT INTO knotrail_feature(name,version,need) VALUES('spans',1,'read')";
    desk.run(feature);
    let opened = Repository::open(&desk.scratch.0.join("graph"), Durability::System);
    let told = opened.map(|_| ()).unwrap_err().to_string();
    assert!(told.contains("spans") && told.contains("read"), "{told}");
}
/// It is whole and from an earlier time. So it names an entry that is no longer the
/// last one.
#[test]
fn an_older_row_of_a_session_is_refused() {
    let mut desk = Desk::new();
    let sessions = desk.sessions(ROOMY);
    let mut s = observed(&desk.graph(), [1, 2]);
    sessions.save(&mut desk.repo, NAME, &mut s).unwrap();
    desk.run("CREATE TABLE kept AS SELECT * FROM knotrail_session");
    s.observe(&desk.graph(), [(1, 3)]).unwrap();
    sessions.save(&mut desk.repo, NAME, &mut s).unwrap();
    desk.run("INSERT OR REPLACE INTO knotrail_session SELECT * FROM kept");
    let refused = sessions.open(&desk.repo, NAME, Sums, &desk.store, LIMITS);
    assert!(matches!(refused, Err(Unopened::Saved(Failed::Unread(_)))));
    s.observe(&desk.graph(), [(1, 4)]).unwrap();
    assert!(sessions.save(&mut desk.repo, NAME, &mut s).is_err());
}
/// The rows of the ticks follow from the log, and so do the learned commits.
#[test]
fn an_evolution_that_lost_a_tick_learns_again() {
    for damage in [
        "DELETE FROM knotrail_tick WHERE tick=1",
        "UPDATE knotrail_tick SET digest=zeroblob(32) WHERE tick=1",
    ] {
        let mut desk = Desk::new();
        let sessions = desk.sessions(ROOMY);
        let mut e = Evolution::new(Sums, &desk.graph(), LIMITS).unwrap();
        for value in [1, 2, 3] {
            e.observe(&mut desk.store, [(1, value)]).unwrap();
        }
        sessions
            .save_evolution(&mut desk.repo, NAME, &mut e)
            .unwrap();
        assert_eq!(desk.run(damage), 1);
        let store = &mut desk.store;
        let again = sessions.open_evolution(&desk.repo, NAME, Sums, store, LIMITS);
        let mut again = again.unwrap().unwrap();
        again.settle(store).unwrap();
        assert_eq!(again.session().spent().physical.operations, 0);
        assert_eq!(live(again.session()), live(e.session()));
        sessions
            .save_evolution(&mut desk.repo, NAME, &mut again)
            .unwrap();
        desk.audit().unwrap();
    }
}
#[test]
fn a_session_is_no_evolution_and_a_probe_is_nothing() {
    let mut desk = Desk::new();
    let sessions = desk.sessions(ROOMY);
    let mut s = observed(&desk.graph(), [1]);
    let mut e = Evolution::new(Sums, &desk.graph(), LIMITS).unwrap();
    sessions.save(&mut desk.repo, NAME, &mut s).unwrap();
    sessions
        .save_evolution(&mut desk.repo, OTHER, &mut e)
        .unwrap();
    let store = &mut desk.store;
    let wrong = sessions.open_evolution(&desk.repo, NAME, Sums, store, LIMITS);
    assert!(matches!(wrong, Err(Unopened::Saved(Failed::Kind))));
    let wrong = sessions.open(&desk.repo, OTHER, Sums, store, LIMITS);
    assert!(matches!(wrong, Err(Unopened::Saved(Failed::Kind))));
}
/// Reads the same bytes as other numbers.
struct Halves;
impl Codec for Halves {
    type Value = u64;
    fn version(&self) -> Pin {
        pin(b"halves")
    }
    fn encode(&self, value: &u64) -> Vec<u8> {
        Bytes.encode(&(value / 2))
    }
    fn decode(&self, bytes: &[u8]) -> Option<u64> {
        Some(Bytes.decode(bytes)? * 2)
    }
}
#[test]
fn another_contract_is_refused_by_name() {
    let mut desk = Desk::new();
    let sessions = desk.sessions(ROOMY);
    let mut s = observed(&desk.graph(), [1]);
    sessions.save(&mut desk.repo, NAME, &mut s).unwrap();
    let halves = Arc::new(Sessions::of(&mut desk.repo, Halves, ROOMY).unwrap());
    let refused = halves.open(&desk.repo, NAME, Sums, &desk.store, LIMITS);
    let Err(Unopened::Unmade(Unmade::Contract { logged, given, .. })) = refused else {
        panic!("not refused");
    };
    assert_eq!(*logged, ExecutionContract::of(&Sums, &Bytes));
    assert_eq!(*given, ExecutionContract::of(&Sums, &Halves));
}
/// Moves the repository away while a result is written.
struct Moving {
    from: std::path::PathBuf,
    to: std::path::PathBuf,
}
impl Codec for Moving {
    type Value = u64;
    fn version(&self) -> Pin {
        Bytes.version()
    }
    fn encode(&self, value: &u64) -> Vec<u8> {
        if self.from.exists() {
            std::fs::rename(&self.from, &self.to).unwrap();
        }
        Bytes.encode(value)
    }
    fn decode(&self, bytes: &[u8]) -> Option<u64> {
        Bytes.decode(bytes)
    }
}
#[test]
fn a_failure_after_a_save_says_that_it_was_saved() {
    let mut desk = Desk::new();
    let [from, to] = ["graph", "away"].map(|name| desk.scratch.0.join(name));
    // All that was written is in the file itself.
    let codec = Moving {
        from: from.clone(),
        to: to.clone(),
    };
    let sessions = Sessions::of(&mut desk.repo, codec, ROOMY).unwrap();
    let mut s = observed(&desk.graph(), [1]);
    let done = sessions.save(&mut desk.repo, NAME, &mut s);
    let Err(Failed::Store(Failure::Committed(why))) = done else {
        panic!("{done:?}");
    };
    assert!(matches!(*why, Failure::Io(_)));
    // Before anything is written it is an ordinary refusal.
    let done = sessions.save(&mut desk.repo, NAME, &mut s);
    assert!(
        matches!(done, Err(Failed::Store(Failure::Io(_)))),
        "{done:?}"
    );
    std::fs::rename(&to, &from).unwrap();
    let sessions = desk.sessions(ROOMY);
    assert_eq!(live(&desk.open(&sessions, LIMITS)), live(&s));
}
/// The same numbers, the other way round.
struct Backwards;
impl Codec for Backwards {
    type Value = u64;
    fn version(&self) -> Pin {
        pin(b"u64, big endian")
    }
    fn encode(&self, value: &u64) -> Vec<u8> {
        value.to_be_bytes().to_vec()
    }
    fn decode(&self, bytes: &[u8]) -> Option<u64> {
        Some(u64::from_be_bytes(bytes.try_into().ok()?))
    }
}
/// The causes are the same, since they do not say how a value is written.
#[test]
fn two_codecs_have_a_result_each() {
    let mut desk = Desk::new();
    let one = desk.sessions(ROOMY);
    let two = Arc::new(Sessions::of(&mut desk.repo, Backwards, ROOMY).unwrap());
    let [mut s, mut t] = [0; 2].map(|_| observed(&desk.graph(), [1]));
    for value in [2, 3] {
        one.save(&mut desk.repo, NAME, &mut s).unwrap();
        two.save(&mut desk.repo, OTHER, &mut t).unwrap();
        desk.audit().unwrap();
        desk.audit_of(OTHER).unwrap();
        let again = desk.open(&one, LIMITS);
        assert_eq!(live(&again), live(&s));
        let other = two.open(&desk.repo, OTHER, Sums, &desk.store, LIMITS);
        assert_eq!(live(&other.unwrap().unwrap()), live(&t));
        assert_eq!((one.rejected(), two.rejected()), (0, 0));
        s.observe(&desk.graph(), [(1, value)]).unwrap();
        t.observe(&desk.graph(), [(1, value)]).unwrap();
    }
}
/// However little may be held, that much is held at most, and only time is lost.
#[test]
fn everything_derived_stays_below_one_limit() {
    let mut left = vec![];
    for room in [0, 100, 250, 1000, 3000, ROOMY] {
        let mut desk = Desk::new();
        let sessions = desk.sessions(room);
        let mut s = Session::new(Sums, &desk.graph(), LIMITS).unwrap();
        for value in 0..12 {
            s.observe(&desk.graph(), [(1, value)]).unwrap();
            if value % 3 == 2 {
                s.intervene(&desk.graph(), value - 1, 2, Some(value))
                    .unwrap();
            }
            sessions.save(&mut desk.repo, NAME, &mut s).unwrap();
            assert!(sessions.held(&desk.repo).unwrap() <= room);
            desk.audit().unwrap();
        }
        let mut again = desk.open(&sessions, LIMITS);
        assert_eq!(sessions.rejected(), 0);
        left.push(settled(&again));
        // The last tick is the last to go.
        if settled(&again) > 0 {
            assert!((1..=NODES).any(|id| again.value(11, id).is_some()));
        }
        again.settle(&desk.graph()).unwrap();
        assert_eq!(live(&again), live(&s));
    }
    assert!(left.is_sorted() && left[0] == 0, "{left:?}");
    assert_eq!(left[5], 12 * NODES as usize);
}
/// A tick changes what it changes, however many there are.
#[test]
fn a_later_save_writes_only_what_is_new() {
    let mut desk = Desk::new();
    let sessions = desk.sessions(ROOMY);
    let mut s = observed(&desk.graph(), 0..12);
    sessions.save(&mut desk.repo, NAME, &mut s).unwrap();
    s.observe(&desk.graph(), [(1, 5)]).unwrap();
    sessions.save(&mut desk.repo, NAME, &mut s).unwrap();
    let written = sessions.written();
    assert_eq!(
        (written.entries, written.rows, written.results),
        (1, NODES, NODES)
    );
    // The same after opening it again, and nothing if nothing changed.
    let mut s = desk.open(&sessions, LIMITS);
    sessions.save(&mut desk.repo, NAME, &mut s).unwrap();
    let written = sessions.written();
    assert_eq!((written.entries, written.rows, written.results), (0, 0, 0));
    s.observe(&desk.graph(), [(1, 6)]).unwrap();
    sessions.save(&mut desk.repo, NAME, &mut s).unwrap();
    let written = sessions.written();
    assert_eq!(
        (written.entries, written.rows, written.results),
        (1, NODES, NODES)
    );
    assert_eq!(
        desk.count("SELECT count(*) FROM knotrail_result WHERE holders<>1"),
        0
    );
}
