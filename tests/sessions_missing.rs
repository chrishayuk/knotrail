#![cfg(all(feature = "compute", feature = "sqlite"))]
//! A missing result may cost work. It never changes an answer. This is a condition
//! for v0.9, in `docs/acceptance.md`.
#[allow(dead_code)]
mod learning;
#[allow(dead_code)]
mod logged;
#[path = "random/xorshift_high.rs"]
mod random;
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
use together::{GoesOn, History, Met, Next, Runs};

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
const HARM: [&str; 9] = [
    "DELETE FROM knotrail_placed WHERE (node*7+first+?1)%?2=0",
    "UPDATE knotrail_placed SET digest=zeroblob(32) WHERE (node*7+first+?1)%?2=0",
    "UPDATE knotrail_placed SET result=result+1 WHERE (node*7+first+?1)%?2=0",
    "DELETE FROM knotrail_result WHERE (number+?1)%?2=0",
    "UPDATE knotrail_result SET value=zeroblob(8) WHERE (number+?1)%?2=0",
    "UPDATE knotrail_result SET digest=zeroblob(32) WHERE (number+?1)%?2=0",
    "DELETE FROM knotrail_tick WHERE (tick+?1)%?2=0",
    "UPDATE knotrail_tick SET digest=zeroblob(32) WHERE (tick+?1)%?2=0",
    "DELETE FROM knotrail_derived WHERE (session+?1)%?2>=0",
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
            held: 0,
            indexes: vec![],
        }
    }
    fn save(&mut self, runs: &mut Runs) -> Arc<Sessions<Bits>> {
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
    fn go_on(&mut self, runs: &mut Runs, _: &mut Store<'static>) -> Option<Next> {
        let sessions = self.save(runs);
        if self.r.next(6) == 0 {
            // Somebody else drops every commit that nothing names. Whoever goes on
            // without opening again has read some of what is gone.
            let whole = self.repo.load(Verify::OnRead).unwrap();
            self.repo.compact(&whole, &[], 1 << 20).unwrap();
        }
        if !self.loses {
            let tx = self.db.transaction().unwrap();
            tables::audit(&tx, &self.repo.lineage(), NAME).unwrap();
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
    let (mut met, mut held) = (Met::default(), vec![]);
    for seed in 1..=seeds {
        for evolves in [false, true] {
            for evaluation in [Evaluation::Eager, Evaluation::OnDemand] {
                let history = History {
                    seed,
                    calls: 24,
                    evolves,
                    evaluation,
                    extra: &[],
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
            assert_eq!(status(&other, 10), status(&one, 10), "{loss}");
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
            let sessions = way.save(&mut other);
            let (saved, _) = way.open(&sessions);
            assert!(
                seen(saved.session()) == right,
                "{evolves} {evaluation:?} {loss}"
            );
        }
    }
}
