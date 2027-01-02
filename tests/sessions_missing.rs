#![cfg(all(feature = "compute", feature = "sqlite"))]
//! A missing result may cost work. It never changes an answer. This is a condition
//! for v0.9, in `docs/acceptance.md`.
#[allow(dead_code)]
mod learning;
#[allow(dead_code)]
mod logged;
#[path = "random/xorshift_high.rs"]
mod random;
#[path = "missing/replaced.rs"]
mod replaced;
#[path = "saved/scratch.rs"]
mod scratch;
#[path = "missing/mod.rs"]
mod together;

use knotrail::{compute::*, ordered2::*, Pin};
use logged::{seen, Bits, Seen};
use random::Random;
use rusqlite::{params, Connection};
use scratch::Scratch;
use std::sync::Arc;
use together::{Extra, GoesOn, History, Met, Next, Runs};

const NAME: &str = "main";
const ROOMY: u64 = 1 << 24;
/// Less than two rows and their results take.
const ONE: u64 = 420;

impl Random {
    fn next(&mut self, below: u64) -> u64 {
        self.draw() % below
    }
    fn number(&mut self) -> f64 {
        self.next(24) as f64 / 8.0
    }
}
/// Saves into a repository of its own, and opens what that kept.
struct Saves<'a> {
    history: &'a History<'a>,
    _scratch: Scratch,
    repo: Repository,
    db: Connection,
    r: Random,
    room: Room,
    /// One in so many saves is opened again.
    opens: u64,
    /// Whether rows are removed and damaged after a save.
    loses: bool,
    /// One in so many saves makes a checkpoint, or none does.
    marks: Option<u64>,
    /// Checkpoints that were verified.
    marked: usize,
    /// The most bytes that a save left there.
    held: u64,
    /// Of the graphs to begin with, for every other history. Then nobody is asked
    /// who reads an earlier tick when it opens.
    indexes: Vec<(Pin, Index)>,
}
#[derive(Clone, Copy)]
enum Room {
    Is(u64),
    /// Another one for every save, so rows go and come again.
    Any,
}
/// Everything derived that a row of the file can lose.
const HARM: [&str; 11] = [
    "DELETE FROM knotrail_placed WHERE (node*7+first+?1)%?2=0",
    "UPDATE knotrail_placed SET digest=zeroblob(32) WHERE (node*7+first+?1)%?2=0",
    "UPDATE knotrail_placed SET result=result+1 WHERE (node*7+first+?1)%?2=0",
    "DELETE FROM knotrail_result WHERE (number+?1)%?2=0",
    "UPDATE knotrail_result SET value=zeroblob(8) WHERE (number+?1)%?2=0",
    "UPDATE knotrail_result SET digest=zeroblob(32) WHERE (number+?1)%?2=0",
    "DELETE FROM knotrail_tick WHERE (tick+?1)%?2=0",
    "UPDATE knotrail_tick SET digest=zeroblob(32) WHERE (tick+?1)%?2=0",
    "DELETE FROM knotrail_derived WHERE (session+?1)%?2>=0",
    "UPDATE knotrail_derived SET gaps=0 WHERE (session+?1)%?2>=0",
    "UPDATE knotrail_result SET holders=0 WHERE (number+?1)%?2=0",
];
impl<'a> Saves<'a> {
    fn new(history: &'a History<'a>, room: Room, opens: u64, loses: bool) -> Self {
        let scratch = Scratch::new();
        let file = scratch.0.join("graph");
        let repo = Repository::create(&file, Durability::System).unwrap();
        Self {
            history,
            _scratch: scratch,
            repo,
            db: Connection::open(&file).unwrap(),
            r: Random(history.seed ^ 0x5DEE_CE66),
            room,
            opens,
            loses,
            marks: None,
            marked: 0,
            held: 0,
            indexes: vec![],
        }
    }
    fn save(&mut self, runs: &mut Runs) -> Arc<Sessions<Bits>> {
        replaced::publish(&mut self.repo, runs);
        let room = match self.room {
            Room::Is(room) => room,
            Room::Any => [0, ONE, 3000, 10_000, ROOMY][self.r.next(5) as usize],
        };
        let sessions = Arc::new(Sessions::of(&mut self.repo, Bits, room).unwrap());
        match runs {
            Runs::Session(s) => sessions.save(&mut self.repo, NAME, s).unwrap(),
            Runs::Evolution(e) => sessions.save_evolution(&mut self.repo, NAME, e).unwrap(),
        }
        let session = runs.session();
        let first = session.revision_at(0).unwrap_or(session.revision());
        for (_, index) in self.indexes.iter().filter(|(graph, _)| *graph == first) {
            sessions.save_index(&mut self.repo, NAME, index).unwrap();
        }
        self.held = self.held.max(sessions.held(&self.repo).unwrap());
        assert!(self.held <= room || matches!(self.room, Room::Any));
        sessions
    }
    /// If a save drops all results because one is damaged, the session gives up what it took of
    /// them. It computes that again, and this save writes it.
    fn save_again(&mut self, runs: &mut Runs, store: &Store<'_>) -> Arc<Sessions<Bits>> {
        runs.settle(store);
        self.save(runs)
    }
    /// Make a checkpoint, have it verified and take that in, as somebody does who wants
    /// to go on from there. Returns the room that all was saved with.
    fn mark(
        &mut self,
        runs: &mut Runs,
        store: &Store<'_>,
        sessions: Arc<Sessions<Bits>>,
    ) -> Arc<Sessions<Bits>> {
        let ticks = runs.session().ticks();
        let is_new = |s: &Session<_>| s.checkpoints().last().is_none_or(|last| last.ticks < ticks);
        if ticks == 0 || !is_new(runs.session()) {
            return sessions;
        }
        match runs {
            Runs::Session(s) => {
                let graph = Graph::open(store, s.revision()).unwrap();
                let checkpoint = s.checkpoint(&graph, &Bits).unwrap();
                let saved = sessions.save_checkpoint(&mut self.repo, NAME, s, &checkpoint);
                saved.unwrap();
            }
            Runs::Evolution(e) => {
                let checkpoint = e.checkpoint(store, &Bits).unwrap();
                let repo = &mut self.repo;
                let saved = sessions.save_evolution_checkpoint(repo, NAME, e, &checkpoint);
                saved.unwrap();
            }
        }
        let log = sessions.log(&self.repo, NAME).unwrap().unwrap();
        let entry = log.entries().last().unwrap().number();
        let mut whole = self.repo.load(Verify::OnRead).unwrap();
        let (ops, free) = (self.history.pupil(), Budget::UNLIMITED);
        let options = self.history.options();
        let receipt = match runs {
            Runs::Session(_) => log.verify_session(entry, ops, &Bits, &whole, options, free),
            Runs::Evolution(_) => {
                log.verify_evolution(entry, ops, &Bits, &mut whole, options, free)
            }
        };
        let receipt = receipt.unwrap();
        assert_eq!(receipt.finding, None);
        let admitted = match runs {
            Runs::Session(s) => s.admit(&receipt),
            Runs::Evolution(e) => e.admit(&receipt),
        };
        assert_eq!(admitted, Ok(true));
        self.marked += 1;
        self.save(runs)
    }
    fn harm(&mut self) {
        for _ in 0..self.r.next(3) {
            let what = HARM[self.r.next(HARM.len() as u64) as usize];
            let every = 1 + self.r.next(12) as i64;
            let first = self.r.next(12) as i64;
            self.db.execute(what, params![first, every]).unwrap();
        }
    }
}
impl GoesOn for Saves<'_> {
    fn begin(&mut self, commits: &[Commit]) -> Store<'static> {
        for (number, commit) in commits.iter().enumerate() {
            let branch = format!("base {number}");
            self.repo.publish(&branch, commit, &[]).unwrap();
        }
        let store = self.repo.load(Verify::OnRead).unwrap();
        for commit in commits.iter().filter(|_| self.history.seed % 2 == 1) {
            let graph = Graph::open(&store, commit.pin()).unwrap();
            let index = DeclaredIndex::build(&self.history.pupil(), &graph).unwrap();
            self.indexes.push((commit.pin(), index));
        }
        store
    }
    fn leaves_lost(&self) -> bool {
        self.marked > 0
    }
    fn go_on(&mut self, runs: &mut Runs, store: &mut Store<'static>) -> Option<Next> {
        let mut sessions = self.save(runs);
        if self.marks.is_some_and(|marks| self.r.next(marks) == 0) {
            sessions = self.mark(runs, store, sessions);
        }
        if self.r.next(6) == 0 {
            // Somebody else drops every commit that nothing names. Whoever goes on
            // without opening again has read some of what is gone.
            let whole = self.repo.load(Verify::OnRead).unwrap();
            match self.repo.compact(&whole, &[], 1 << 20) {
                // A row of a tick was damaged, and nobody has opened it since.
                Err(Failure::Unnamed { .. }) if self.loses => {}
                done => _ = done.unwrap(),
            }
        }
        if !self.loses {
            let tx = self.db.transaction().unwrap();
            _ = tables::audit(&tx, &self.repo.lineage(), NAME).unwrap();
        } else {
            self.harm();
        }
        if self.r.next(self.opens) > 0 {
            return None;
        }
        Some(self.open(&sessions))
    }
}
impl Saves<'_> {
    fn open(&self, sessions: &Arc<Sessions<Bits>>) -> Next {
        let mut store = self.repo.load(Verify::OnRead).unwrap();
        let (ops, options) = (self.history.pupil(), self.history.options());
        let next = match self.history.evolves {
            true => {
                let opened = sessions.open_evolution(&self.repo, NAME, ops, &mut store, options);
                Runs::Evolution(Box::new(opened.unwrap().unwrap()))
            }
            false => {
                let opened = sessions.open(&self.repo, NAME, ops, &store, options);
                Runs::Session(Box::new(opened.unwrap().unwrap()))
            }
        };
        (next, store)
    }
}
/// A session and an evolution, each with its results at once and on demand, with
/// some seeds each. Returns the most that each run held.
fn under(
    room: impl Fn(usize) -> Room,
    opens: u64,
    loses: bool,
    seeds: u64,
) -> (Met, Vec<(u64, Seen)>) {
    under_told(&[], room, opens, loses, seeds)
}
/// The same, told more than the usual calls.
fn under_told(
    extra: &[Extra],
    room: impl Fn(usize) -> Room,
    opens: u64,
    loses: bool,
    seeds: u64,
) -> (Met, Vec<(u64, Seen)>) {
    let (mut met, mut held) = (Met::default(), vec![]);
    for seed in 1..=seeds {
        for evolves in [false, true] {
            for evaluation in [Evaluation::Eager, Evaluation::OnDemand] {
                let history = History {
                    seed,
                    calls: 24,
                    evolves,
                    evaluation,
                    extra,
                };
                let mut way = Saves::new(&history, room(held.len()), opens, loses);
                let last = history.run(&mut way, &mut met);
                held.push((way.held, last));
            }
        }
    }
    println!("{met:?}");
    assert!(
        met.refused > 0 && met.learned > 0 && met.interrupted > 0,
        "{met:?}"
    );
    (met, held)
}
#[test]
fn no_answer_depends_on_how_much_room_there_is() {
    let (met, whole) = under(|_| Room::Is(ROOMY), 1, false, 6);
    assert_eq!(met.lossy, 0, "{met:?}");
    let exactly = |run: usize| Room::Is(whole[run].0);
    let (met, same) = under(exactly, 1, false, 6);
    assert!(met.lossy == 0 && same == whole, "{met:?}");
    for (part, least) in [(1, 0), (2, 100), (4, 200)] {
        // The least that is less, a half and a quarter of what is needed.
        let less = |run: usize| Room::Is((whole[run].0 - 1) / part);
        let (met, _) = under(less, 1, false, 6);
        assert!(met.lossy > least, "{met:?}");
    }
}
#[test]
fn no_answer_depends_on_whether_there_are_results_at_all() {
    for room in [ONE, 0] {
        let (met, _) = under(|_| Room::Is(room), 1, false, 6);
        assert!(met.lossy > 300, "{met:?}");
    }
}
#[test]
fn no_answer_depends_on_which_results_are_lost() {
    let (met, _) = under(|_| Room::Is(ROOMY), 1, true, 24);
    assert!(met.lossy > 500, "{met:?}");
}
#[test]
fn no_answer_depends_on_how_often_results_are_dropped_and_come_again() {
    for opens in [1, 3] {
        let (met, _) = under(|_| Room::Any, opens, false, 12);
        assert!(met.lossy > 100, "{met:?}");
    }
    // The same with rows that somebody removed.
    let (met, _) = under(|_| Room::Any, 2, true, 12);
    assert!(met.lossy > 100, "{met:?}");
}
/// Changes far in the past of a history of so many ticks, with checkpoints and stops
/// anywhere, under limits from none to nothing. Every other seed opens with an index.
fn far_back(extra: &[Extra], ticks: u64, calls: usize, seeds: u64) {
    let (mut met, mut marked) = ([0; 5].map(|_| Met::default()), 0);
    for seed in 1..=seeds {
        for evolves in [false, true] {
            for evaluation in [Evaluation::Eager, Evaluation::OnDemand] {
                let history = History {
                    seed,
                    calls,
                    evolves,
                    evaluation,
                    extra,
                };
                let mut whole = 0;
                for (number, met) in met.iter_mut().enumerate() {
                    // All, a third, a thirtieth, less than two results and nothing.
                    let room = [ROOMY.max(ticks << 14), whole / 3, whole / 30, ONE, 0][number];
                    let mut way = Saves::new(&history, Room::Is(room), 2, false);
                    way.marks = Some(4);
                    history.run_after(ticks, &mut way, met);
                    marked += way.marked;
                    whole = whole.max(way.held);
                }
            }
        }
    }
    println!("{marked} checkpoints, {met:?}");
    assert!(marked > 0);
    for (number, met) in met.iter().enumerate() {
        assert!(
            met.deep > 0 && met.learned > 0 && met.indexed > 0,
            "{met:?}"
        );
        assert_eq!(met.lost > 0, number > 0, "{met:?}");
    }
}
#[test]
fn a_change_far_in_the_past_is_right_under_any_limit() {
    far_back(&[], 60, 24, 2);
}
/// The same with KNOTRAIL_TICKS, 2,000 if that is not set. Run it with `--release`.
#[test]
#[ignore = "takes long"]
fn a_change_very_far_in_the_past_is_right_under_any_limit() {
    let ticks = std::env::var("KNOTRAIL_TICKS").map_or(2000, |n| n.parse().unwrap());
    far_back(&[], ticks, 24, 2);
}
/// About one call in five replaces a part of the graph.
const REPLACES: [Extra; 3] = [replaced::take_up; 3];
/// A session and an evolution ran on replacements, the first `kinds` of them all and the
/// wrong one never, and also where ticks had run already.
fn assert_replaced(kinds: usize) {
    let tally = replaced::tally();
    println!("{tally:?}");
    let (wrong, right) = tally.accepted.split_last().unwrap();
    assert!(
        *wrong == 0 && right[..kinds].iter().all(|n| *n > 0),
        "{tally:?}"
    );
    let all = [tally.rejected, tally.back, tally.sessions, tally.evolutions];
    assert!(all.iter().all(|n| *n > 20), "{tally:?}");
}
#[test]
fn no_answer_depends_on_room_when_parts_are_replaced() {
    let (met, whole) = under_told(&REPLACES, |_| Room::Is(ROOMY), 1, false, 6);
    assert_eq!(met.lossy, 0, "{met:?}");
    let exactly = |run: usize| Room::Is(whole[run].0);
    let (met, same) = under_told(&REPLACES, exactly, 1, false, 6);
    assert!(met.lossy == 0 && same == whole, "{met:?}");
    for (part, least) in [(1, 0), (2, 100), (4, 200)] {
        let less = |run: usize| Room::Is((whole[run].0 - 1) / part);
        let (met, last) = under_told(&REPLACES, less, 1, false, 6);
        assert!(met.lossy > least, "{met:?}");
        assert!(last.iter().zip(&whole).all(|(a, b)| a.1 == b.1));
    }
    assert_replaced(4);
}
#[test]
fn no_answer_depends_on_whether_there_are_results_when_parts_are_replaced() {
    for room in [ONE, 0] {
        let (met, _) = under_told(&REPLACES, |_| Room::Is(room), 1, false, 6);
        assert!(met.lossy > 300, "{met:?}");
    }
    assert_replaced(4);
}
#[test]
fn no_answer_depends_on_which_results_are_lost_when_parts_are_replaced() {
    let (met, _) = under_told(&REPLACES, |_| Room::Is(ROOMY), 1, true, 24);
    assert!(met.lossy > 500, "{met:?}");
    let (met, _) = under_told(&REPLACES, |_| Room::Any, 3, true, 12);
    assert!(met.lossy > 100, "{met:?}");
    assert_replaced(4);
}
#[test]
fn a_part_replaced_far_in_the_past_is_right_under_any_limit() {
    far_back(&REPLACES, 60, 24, 2);
    assert_replaced(3);
}
/// Everything by which it is told whether a saved result can be used, damaged. The
/// list is in `docs/session-format.md`.
const MARKS: [&str; 19] = [
    "UPDATE knotrail_derived SET gaps=0",
    "UPDATE knotrail_derived SET gaps=gaps+1",
    "UPDATE knotrail_derived SET turn=turn+1",
    "UPDATE knotrail_derived SET rows=rows-1",
    "UPDATE knotrail_derived SET sum=zeroblob(32)",
    "UPDATE knotrail_derived SET bytes=0",
    "UPDATE knotrail_derived SET digest=zeroblob(32)",
    "DELETE FROM knotrail_derived",
    // As it was some saves before, in part and all of it.
    "INSERT OR REPLACE INTO knotrail_derived SELECT * FROM kept_derived",
    "INSERT OR REPLACE INTO knotrail_placed SELECT * FROM kept_placed",
    "DELETE FROM knotrail_placed; INSERT INTO knotrail_placed SELECT * FROM kept_placed;
     INSERT OR REPLACE INTO knotrail_derived SELECT * FROM kept_derived",
    "DELETE FROM knotrail_placed; INSERT INTO knotrail_placed SELECT * FROM kept_placed;
     DELETE FROM knotrail_result; INSERT INTO knotrail_result SELECT * FROM kept_result;
     INSERT OR REPLACE INTO knotrail_derived SELECT * FROM kept_derived",
    // What belongs to another session.
    "UPDATE knotrail_placed SET session=-session; UPDATE knotrail_placed SET session=3+session",
    "UPDATE knotrail_derived SET session=-session WHERE session>0;
     UPDATE knotrail_derived SET session=3+session WHERE session<0",
    "UPDATE knotrail_placed SET session=-session; UPDATE knotrail_placed SET session=3+session;
     UPDATE knotrail_derived SET session=-session WHERE session>0;
     UPDATE knotrail_derived SET session=3+session WHERE session<0",
    // What a single row says of itself.
    "UPDATE knotrail_placed SET until=until-1",
    "UPDATE knotrail_placed SET result=(SELECT min(number) FROM knotrail_result)",
    "UPDATE knotrail_result SET holders=0",
    "UPDATE knotrail_result SET codec=codec+1",
];
/// How a session comes to its last save.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Path {
    /// With too little room for all rows.
    Short,
    /// And once more, with room but nothing new.
    ShortTwice,
    /// It was opened from a short one and saved while the lost result was in doubt.
    OpenedShort,
    /// It was opened from a short one, computed what was lost and saved without results.
    WithoutResults,
    /// Somebody else needed the room of its rows. It saves with nothing new.
    Crowded,
}
const PATHS: [Path; 5] = [
    Path::Short,
    Path::ShortTwice,
    Path::OpenedShort,
    Path::WithoutResults,
    Path::Crowded,
];
impl Saves<'_> {
    fn is_open(&self, node: u64) -> bool {
        let sql = "SELECT count(*) FROM knotrail_placed WHERE node=?1 AND until=?2 AND session=1";
        let found = self
            .db
            .query_row(sql, [node as i64, i64::MAX], |r| r.get(0));
        found.map(|n: i64| n > 0).unwrap()
    }
    /// Save with ever less room, until there is none for a result of the first. The
    /// others, which are above it, still have a row.
    /// `most` is where to begin, and afterwards how much it was.
    fn save_short(
        &mut self,
        runs: &mut Runs,
        (name, nodes): (&str, &[u64]),
        most: &mut u64,
    ) -> Arc<Sessions<Bits>> {
        for room in (0..=*most).rev().step_by(64) {
            let sessions = Arc::new(Sessions::of(&mut self.repo, Bits, room).unwrap());
            match runs {
                Runs::Session(s) => sessions.save(&mut self.repo, name, s).unwrap(),
                Runs::Evolution(e) => sessions.save_evolution(&mut self.repo, name, e).unwrap(),
            }
            if !self.is_open(nodes[0]) {
                assert!(nodes[1..].iter().all(|node| self.is_open(*node)));
                *most = room;
                return sessions;
            }
        }
        panic!("it had room for everything");
    }
    fn take(&mut self, path: Path, one: &mut Runs, most: &mut u64) -> Arc<Sessions<Bits>> {
        if path == Path::Crowded {
            let (mut other, _) = self.history.begin_again(&self.repo);
            self.save_short(&mut other, ("other", &[3, 9, 10]), most);
            return self.save(one);
        }
        let sessions = self.save_short(one, (NAME, &[3, 9, 10]), most);
        match path {
            Path::Short | Path::Crowded => sessions,
            Path::ShortTwice => self.save(one),
            Path::OpenedShort => {
                let (mut other, _) = self.open(&sessions);
                self.save(&mut other)
            }
            Path::WithoutResults => {
                let (mut other, store) = self.open(&sessions);
                other.settle(&store);
                let lineage = self.repo.lineage();
                let tx = self.db.transaction().unwrap();
                _ = tables::save(&tx, &lineage, NAME, &Bits, other.session(), None).unwrap();
                tx.commit().unwrap();
                sessions
            }
        }
    }
    fn audit(&mut self) -> Result<(), tables::Failed> {
        let tx = self.db.transaction().unwrap();
        tables::audit(&tx, &self.repo.lineage(), NAME).map(|_| ())
    }
}
/// The limit takes the result of 3 at the last tick, and 9 and 10 above it still hold.
/// A row says that something is missing. Whatever happens to that row, the next
/// ticks are right.
#[test]
fn a_tick_after_a_dropped_result_is_right_whatever_the_file_says_of_it() {
    for (seed, evolves) in [(0, true), (1, false)] {
        let history = History {
            seed,
            calls: 0,
            evolves,
            evaluation: Evaluation::OnDemand,
            extra: &[],
        };
        // The room that is too little, alone and with somebody else in it.
        let mut most = [1 << 14; 2];
        let damages = [None].into_iter().chain(MARKS.map(Some));
        let all = PATHS.into_iter().flat_map(|path| {
            let damages = damages.clone();
            damages.map(move |damage| (path, damage))
        });
        for (number, (path, damage)) in all.enumerate() {
            // Each of them with one of the two histories.
            if damage.is_some() && number as u64 % 2 != seed {
                continue;
            }
            let at = format!("{seed} {evolves} {path:?} {damage:?}");
            let mut way = Saves::new(&history, Room::Is(ROOMY), 1, false);
            let (mut one, mut store) = history.begin(&mut way);
            for tick in 0..4 {
                one.observe(&mut store, vec![]).unwrap();
                one.settle(&store);
                way.save(&mut one);
                if tick == 2 {
                    let sql = "CREATE TABLE kept_derived AS SELECT * FROM knotrail_derived;
                               CREATE TABLE kept_placed AS SELECT * FROM knotrail_placed;
                               CREATE TABLE kept_result AS SELECT * FROM knotrail_result";
                    way.db.execute_batch(sql).unwrap();
                }
            }
            let sessions = way.take(
                path,
                &mut one,
                &mut most[usize::from(path == Path::Crowded)],
            );
            way.audit().unwrap();
            if let Some(damage) = damage {
                way.db.execute_batch(damage).unwrap();
                let refused = way.audit();
                use tables::Failed::{Derived, Placed, Result};
                let is_noticed = matches!(refused, Err(Derived | Placed { .. } | Result(_)));
                assert!(is_noticed, "{at} {refused:?}");
            }
            let (mut other, mut left) = way.open(&sessions);
            // A call that adds no tick leaves in doubt what it was not about.
            for (runs, store) in [(&mut one, &mut store), (&mut other, &mut left)] {
                runs.intervene(store, (3, 14), Some(5.0)).unwrap();
            }
            assert_eq!(other.session().value(3, 3), None);
            for _ in 0..2 {
                one.observe(&mut store, vec![]).unwrap();
                other.observe(&mut left, vec![]).unwrap();
            }
            one.settle(&store);
            other.settle(&left);
            let right = seen(one.session());
            assert!(seen(other.session()) == right, "{at}");
            // Saving it repairs what was damaged, but what no answer rests on.
            let mut sessions = way.save(&mut other);
            if way.audit().is_err() {
                let sql = damage.unwrap();
                assert!(sql.contains("holders") || sql.contains("codec"), "{at}");
                sessions.forget_results(&mut way.repo).unwrap();
                way.audit().unwrap_err();
                sessions = way.save(&mut other);
                way.audit().unwrap();
            }
            if damage.is_some() {
                sessions = way.save_again(&mut other, &left);
            }
            assert!(seen(way.open(&sessions).0.session()) == right, "{at}");
        }
    }
}
/// Only the result of 14 is left, which the last edit changed. So the session knows
/// what it declares, and nothing tells yet that 13, which it reads, reads an earlier
/// tick. An index has to say it before the next one.
#[test]
fn who_reads_an_earlier_tick_is_asked_for_if_only_an_edited_one_is_left() {
    let history = History {
        seed: 1,
        calls: 0,
        evolves: false,
        evaluation: Evaluation::OnDemand,
        extra: &[],
    };
    let mut way = Saves::new(&history, Room::Is(ROOMY), 1, false);
    let (mut one, mut store) = history.begin(&mut way);
    for _ in 0..9 {
        one.observe(&mut store, vec![]).unwrap();
    }
    let tip = one.session().revision();
    let edit = Edit::PutNode(14, learning::body("Sum", 1.0));
    let next = commit(&store, &[tip], &[edit]).unwrap();
    let branch = way.repo.branches().unwrap().into_iter();
    let (branch, _) = branch.into_iter().find(|(_, pin)| *pin == tip).unwrap();
    way.repo.publish(&branch, &next, &[]).unwrap();
    let next = next.admit(&mut store).unwrap();
    let Runs::Session(s) = &mut one else {
        unreachable!()
    };
    s.revise_from(&Graph::open(&store, next).unwrap(), 5, None)
        .unwrap();
    one.settle(&store);
    way.save(&mut one);
    let sessions = way.save_short(&mut one, (NAME, &[13, 14]), &mut (1 << 14));
    let (mut other, mut left) = way.open(&sessions);
    assert!(other.session().is_indexed());
    assert!(other.session().value(8, 14).is_some());
    one.observe(&mut store, vec![]).unwrap();
    other.observe(&mut left, vec![]).unwrap();
    one.settle(&store);
    other.settle(&left);
    assert!(seen(other.session()) == seen(one.session()));
}
/// 3 reads itself one tick ago, 9 reads 3 and 10 reads 9. Only the result of 3 is
/// lost. The other two still hold, and they change with the next tick all the same.
#[test]
fn a_tick_after_one_lost_result_is_right_and_so_is_what_is_saved_then() {
    let losses = [
        "DELETE FROM knotrail_placed WHERE node=3 AND until>9",
        "UPDATE knotrail_placed SET digest=zeroblob(32) WHERE node=3 AND until>9",
        "DELETE FROM knotrail_result WHERE number IN
         (SELECT result FROM knotrail_placed WHERE node=3 AND until>9)",
        "UPDATE knotrail_result SET digest=zeroblob(32) WHERE number IN
         (SELECT result FROM knotrail_placed WHERE node=3 AND until>9)",
    ];
    for loss in losses {
        for (evolves, evaluation) in [
            (false, Evaluation::Eager),
            (false, Evaluation::OnDemand),
            (true, Evaluation::Eager),
            (true, Evaluation::OnDemand),
        ] {
            let history = History {
                seed: 0,
                calls: 0,
                evolves,
                evaluation,
                extra: &[],
            };
            let mut way = Saves::new(&history, Room::Is(ROOMY), 1, false);
            let (mut one, mut store) = history.begin(&mut way);
            for _ in 0..3 {
                one.observe(&mut store, vec![]).unwrap();
            }
            one.settle(&store);
            let sessions = way.save(&mut one);
            assert!(way.db.execute(loss, []).unwrap() > 0);
            let (mut other, mut left) = way.open(&sessions);
            let status = |runs: &Runs, node| runs.session().value(2, node).copied();
            assert_eq!(status(&other, 3), None, "{loss}");
            // With a row gone, or another digest, none of them speaks any more.
            let is_counted = loss.contains("knotrail_result");
            let expected = status(&one, 10).filter(|_| is_counted);
            assert_eq!(status(&other, 10), expected, "{loss}");
            // Trying a tick out says nothing about the next one.
            if let Runs::Session(s) = &mut other {
                let graph = Graph::open(&left, s.revision()).unwrap();
                s.probe(|probe| _ = probe.observe(&graph, []).unwrap());
            }
            for _ in 0..2 {
                one.observe(&mut store, vec![]).unwrap();
                other.observe(&mut left, vec![]).unwrap();
            }
            one.settle(&store);
            other.settle(&left);
            let right = seen(one.session());
            assert!(
                seen(other.session()) == right,
                "{evolves} {evaluation:?} {loss}"
            );
            let mut sessions = way.save(&mut other);
            // That repairs it.
            way.audit().unwrap();
            if is_counted {
                sessions = way.save_again(&mut other, &left);
            }
            assert!(
                seen(other.session()) == right,
                "{evolves} {evaluation:?} {loss}"
            );
            let (saved, _) = way.open(&sessions);
            assert!(
                seen(saved.session()) == right,
                "{evolves} {evaluation:?} {loss}"
            );
        }
    }
}
