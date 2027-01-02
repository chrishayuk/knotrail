#![cfg(all(feature = "compute", feature = "sqlite"))]
//! After a refutation, a save that needs room drops saved results of other sessions too. **That
//! changes no charge, and nobody becomes trusted by it.** See `docs/doubted-learning.md`, T4.
#[allow(dead_code)]
mod learning;
#[allow(dead_code)]
mod logged;
#[path = "saved/scratch.rs"]
mod scratch;

use knotrail::{compute::*, ordered2::*, Pin};
use learning::{base, LIMITS};
use logged::{seen, Bits, Pupil, Stands, PROMPT, WAITS};
use rusqlite::{params, Connection};
use scratch::Scratch;
use std::{
    collections::BTreeMap,
    path::PathBuf,
    sync::{atomic::Ordering::Relaxed, Arc},
};

const MAIN: &str = "main";
const ROOMY: u64 = 1 << 24;
const FREE: Budget = Budget::UNLIMITED;

fn pupil(drift: u64) -> Pupil {
    let ops = Pupil::default();
    ops.drift.store(drift, Relaxed);
    ops
}
fn told(n: u64) -> [(u64, f64); 2] {
    [(PROMPT, (n % 5) as f64 / 4.0), (WAITS, 1.0)]
}
/// A file, the evolution that is saved in it, and the same one that never stopped and that
/// nobody ever doubted.
struct Desk {
    scratch: Scratch,
    file: PathBuf,
    repo: Repository,
    store: Store<'static>,
    room: u64,
    held: u64,
    main: Evolution<Pupil>,
    right: Evolution<Pupil>,
    right_store: Store<'static>,
    ticks: u64,
    others: u64,
}
impl Desk {
    /// With a refutation, after which the evolution learned everything again.
    fn new(room: u64, held: u64) -> Self {
        let scratch = Scratch::new();
        let file = scratch.0.join("graph");
        let mut repo = Repository::create(&file, Durability::System).unwrap();
        let first = commit(&Store::new(), &[], &base(0.0)).unwrap();
        repo.publish("base", &first, &[]).unwrap();
        let store = repo.load(Verify::OnRead).unwrap();
        let mut right_store = Store::new();
        let pin = first.admit(&mut right_store).unwrap();
        let begun = |store: &Store<'_>, held_ticks| {
            let options = Options {
                held_ticks,
                ..LIMITS
            };
            Evolution::new(pupil(0), &Graph::open(store, pin).unwrap(), options).unwrap()
        };
        let mut desk = Self {
            main: begun(&store, held),
            right: begun(&right_store, u64::MAX),
            scratch,
            file,
            repo,
            store,
            room,
            held,
            right_store,
            ticks: 0,
            others: 0,
        };
        (0..6).for_each(|_| desk.observe());
        desk.save();
        desk.refute();
        desk
    }
    fn sessions(&mut self, room: u64) -> Arc<Sessions<Bits>> {
        Arc::new(Sessions::of(&mut self.repo, Bits, room).unwrap())
    }
    fn save(&mut self) {
        let sessions = self.sessions(self.room);
        let saved = sessions.save_evolution(&mut self.repo, MAIN, &mut self.main);
        saved.unwrap();
    }
    fn open(&mut self) {
        self.store = self.repo.load(Verify::OnRead).unwrap();
        let options = Options {
            held_ticks: self.held,
            ..LIMITS
        };
        let sessions = self.sessions(self.room);
        let (repo, store) = (&self.repo, &mut self.store);
        let opened = sessions.open_evolution(repo, MAIN, pupil(0), store, options);
        self.main = opened.unwrap().unwrap();
    }
    fn observe(&mut self) {
        self.ticks += 1;
        let values = told(self.ticks);
        self.main.observe(&mut self.store, values).unwrap();
        self.right.observe(&mut self.right_store, values).unwrap();
    }
    fn settle(&mut self) {
        self.main.settle(&self.store).unwrap();
        self.right.settle(&self.right_store).unwrap();
    }
    /// What a correction is charged, and what is due.
    fn correct(&mut self, tick: u64, value: f64) -> [u64; 2] {
        let (store, right) = (&mut self.store, &mut self.right_store);
        self.main
            .intervene(store, tick, PROMPT, Some(value))
            .unwrap();
        self.right
            .intervene(right, tick, PROMPT, Some(value))
            .unwrap();
        [&self.main, &self.right].map(|one| one.session().spent().logical.operations)
    }
    /// Somebody else is saved with room for so many bytes of all that is there.
    fn squeeze(&mut self, room: u64) {
        self.others += 1;
        let store = self.repo.load(Verify::OnRead).unwrap();
        let first = self.repo.head("base").unwrap().unwrap();
        let graph = Graph::open(&store, first).unwrap();
        let mut other = Session::new(pupil(0), &graph, LIMITS).unwrap();
        other.observe(&graph, told(self.others)).unwrap();
        let (sessions, name) = (self.sessions(room), format!("other {}", self.others));
        sessions.save(&mut self.repo, &name, &mut other).unwrap();
    }
    /// Somebody else is found to be wrong, and the evolution learns all of it again.
    fn refute(&mut self) {
        self.others += 1;
        let (sessions, name) = (self.sessions(self.room), format!("wrong {}", self.others));
        let mut store = self.repo.load(Verify::OnRead).unwrap();
        let first = self.repo.head("base").unwrap().unwrap();
        let graph = Graph::open(&store, first).unwrap();
        let mut one = Evolution::new(pupil(1), &graph, LIMITS).unwrap();
        one.observe(&mut store, told(self.others)).unwrap();
        one.settle(&store).unwrap();
        let repo = &mut self.repo;
        sessions.save_evolution(repo, &name, &mut one).unwrap();
        let checkpoint = one.checkpoint(&store, &Bits).unwrap();
        sessions
            .save_evolution_checkpoint(repo, &name, &mut one, &checkpoint)
            .unwrap();
        let log = sessions.log(repo, &name).unwrap().unwrap();
        let entry = log.entries().last().unwrap().number();
        let receipt = log.verify_evolution(entry, pupil(0), &Bits, &mut store, LIMITS, FREE);
        assert_eq!(one.admit(&receipt.unwrap()), Ok(true));
        sessions.save_evolution(repo, &name, &mut one).unwrap();
        self.open();
        assert_eq!(self.main.trust(), Trust::Doubtful);
        while !self
            .main
            .learn_again(&mut self.store)
            .unwrap()
            .is_complete()
        {}
        self.save();
        self.settle();
        self.save();
    }
    /// Go on in a copy of the file.
    fn copy(&mut self) {
        self.others += 1;
        self.file = self.scratch.0.join(format!("copy {}", self.others));
        self.repo = self.repo.backup(&self.file).unwrap();
    }
    /// It is trusted, and nothing that it shows is wrong.
    fn check(&self, at: &str) {
        assert_eq!(self.main.trust(), Trust::Unquestioned, "{at}");
        let [here, there] = [&self.main, &self.right].map(|one| seen(one.session()));
        assert_eq!((&here.graphs, here.tip), (&there.graphs, there.tip), "{at}");
        let place = |(tick, id, status, cause)| ((tick, id), (status, cause));
        let right: BTreeMap<_, _> = there.causes().map(place).collect();
        let shown = here.causes().map(place);
        for (place, found) in shown.filter(|(_, found)| *found.0 != Some(Stands::Lost)) {
            if let Some(right) = right.get(&place) {
                assert_eq!(found, *right, "{place:?} {at}");
            }
        }
    }
}
/// It was saved whole or not, held all ticks or two, and the room is taken once or again.
#[test]
fn a_session_that_lost_its_results_for_room_is_charged_what_is_due() {
    for (room, held) in [(ROOMY, u64::MAX), (ROOMY, 2), (2000, 2)] {
        for squeezes in [&[0][..], &[1000], &[3000, 1000, 0]] {
            let mut desk = Desk::new(room, held);
            desk.squeeze(squeezes[0]);
            desk.open();
            squeezes[1..].iter().for_each(|room| desk.squeeze(*room));
            desk.open();
            let at = format!("{room} {held} {squeezes:?}");
            assert!(!desk.main.session().owes(), "{at}");
            desk.check(&at);
            let [charged, due] = desk.correct(2, 3.5);
            assert_eq!(charged, due, "{at}");
            desk.settle();
            desk.check(&at);
        }
    }
}
fn number(file: &PathBuf) -> (Connection, i64) {
    let db = Connection::open(file).unwrap();
    let find = "SELECT id FROM knotrail_session WHERE name='main'";
    let id = db.query_row(find, [], |r| r.get(0)).unwrap();
    (db, id)
}
/// Drop the row that ends first and count that, as v0.9.0 does. It says nothing in the table
/// of refutations, which it does not know.
fn drop_as_before(file: &PathBuf) {
    let (db, id) = number(file);
    let find = "SELECT node,first,digest,result,provenance IS NOT NULL FROM knotrail_placed
        WHERE session=?1 ORDER BY until LIMIT 1";
    type Row = (i64, i64, Pin, i64, bool);
    let read = |r: &rusqlite::Row<'_>| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?));
    let (node, first, digest, result, is_apart): Row = db.query_row(find, [id], read).unwrap();
    let find = "SELECT turn,rows,sum,bytes,gaps,(SELECT digest FROM knotrail_log WHERE
        session=?1 ORDER BY number DESC LIMIT 1) FROM knotrail_derived WHERE session=?1";
    type Count = (i64, i64, Pin, i64, i64, Pin);
    let read = |r: &rusqlite::Row<'_>| {
        Ok((
            r.get(0)?,
            r.get(1)?,
            r.get(2)?,
            r.get(3)?,
            r.get(4)?,
            r.get(5)?,
        ))
    };
    let (turn, rows, mut sum, bytes, gaps, last): Count = db.query_row(find, [id], read).unwrap();
    let (rows, bytes, gaps) = (rows - 1, bytes - if is_apart { 104 } else { 72 }, gaps + 1);
    let words = sum.as_chunks_mut().0.iter_mut();
    for (word, less) in words.zip(digest.as_chunks().0) {
        let left = u64::from_le_bytes(*word).wrapping_sub(u64::from_le_bytes(*less));
        *word = left.to_le_bytes();
    }
    let sealed = [
        b"knotrail.derived.4",
        &id.to_le_bytes()[..],
        &last,
        &turn.to_le_bytes(),
        &rows.to_le_bytes(),
        &sum,
        &bytes.to_le_bytes(),
        &gaps.to_le_bytes(),
    ];
    let sealed = knotrail::pin(&sealed.concat());
    let set = "UPDATE knotrail_derived SET rows=?2,sum=?3,bytes=?4,gaps=?5,digest=?6
        WHERE session=?1";
    db.execute(set, params![id, rows, sum, bytes, gaps, sealed])
        .unwrap();
    let gone = "DELETE FROM knotrail_placed WHERE session=?1 AND node=?2 AND first=?3";
    assert_eq!(db.execute(gone, params![id, node, first]).unwrap(), 1);
    let held = "UPDATE knotrail_result SET holders=holders-1 WHERE number=?1";
    assert_eq!(db.execute(held, [result]).unwrap(), 1);
}
/// Somebody who knows of no refutation counted its rows, so the session gives them up and is
/// charged until it is saved itself. Or some are gone and nobody counted that. Then none is
/// used, and its own list still says who pays. **A save that needs room changes neither.**
#[test]
fn what_was_not_vouched_for_stays_so() {
    for is_counted in [true, false] {
        let mut desk = Desk::new(ROOMY, u64::MAX);
        match is_counted {
            true => drop_as_before(&desk.file),
            false => {
                let (db, id) = number(&desk.file);
                let gone = "DELETE FROM knotrail_placed WHERE session=?1 AND first=2";
                assert!(db.execute(gone, [id]).unwrap() > 0);
            }
        }
        let at = format!("counted: {is_counted}");
        desk.open();
        assert_eq!(desk.main.session().owes(), is_counted, "{at}");
        desk.squeeze(3000);
        desk.open();
        assert_eq!(desk.main.session().owes(), is_counted, "{at}");
        desk.check(&at);
        let [charged, due] = desk.correct(2, 3.5);
        assert_eq!(charged > due, is_counted, "{at}");
        assert!(charged >= due, "{at}");
        desk.settle();
        desk.check(&at);
        desk.save();
        desk.squeeze(1000);
        desk.open();
        let [charged, due] = desk.correct(3, 1.5);
        assert_eq!(charged, due, "{at}");
        desk.check(&at);
    }
}
/// The save that needs room has other results of the same causes, too. One of the two is wrong
/// and nobody can say which, so this session gives up all its rows. **If nothing vouches for the
/// other one, it shares nothing and contradicts nobody.**
#[test]
fn a_save_that_contradicts_a_session_vouches_for_nothing() {
    for (room, is_told) in [(ROOMY, true), (1000, true), (ROOMY, false), (1000, false)] {
        let at = format!("{room}, told: {is_told}");
        let mut desk = Desk::new(ROOMY, u64::MAX);
        let sessions = desk.sessions(room);
        let mut store = desk.repo.load(Verify::OnRead).unwrap();
        let first = desk.repo.head("base").unwrap().unwrap();
        let graph = Graph::open(&store, first).unwrap();
        let mut other = Evolution::new(pupil(2), &graph, LIMITS).unwrap();
        if is_told {
            sessions.begin_evolution(&desk.repo, &mut other).unwrap();
        }
        (1..4).for_each(|n| _ = other.observe(&mut store, told(n)).unwrap());
        other.settle(&store).unwrap();
        let saved = sessions.save_evolution(&mut desk.repo, "other", &mut other);
        saved.unwrap();
        desk.open();
        if is_told {
            assert!(desk.main.session().owes(), "{at}");
        }
        desk.check(&at);
        let [charged, due] = desk.correct(2, 3.5);
        assert_eq!(charged > due, is_told, "{at}: {charged} {due}");
        assert!(charged >= due, "{at}: {charged} {due}");
        desk.settle();
        desk.check(&at);
    }
}
/// Learning, corrections, openings, refutations and copies in turn, with somebody else who
/// needs room between any of them.
#[test]
fn every_charge_is_due_whoever_needs_room_and_when() {
    let mut random = 0x9E37_79B9_7F4A_7C15_u64;
    let mut below = |end: u64| {
        random ^= random << 13;
        random ^= random >> 7;
        random ^= random << 17;
        random % end
    };
    let mut after_squeeze = 0;
    for history in 0..16 {
        let room = [ROOMY, ROOMY, 6000, 2000][below(4) as usize];
        let mut desk = Desk::new(room, [u64::MAX, 2, 4][below(3) as usize]);
        let (mut trail, mut is_squeezed) = (String::new(), false);
        for _ in 0..12 {
            let act = below(10);
            trail += &format!("{act} ");
            let at = format!("{history}, {room}: {trail}");
            match act {
                0 | 1 => {
                    desk.observe();
                    desk.save();
                }
                2..=5 => {
                    desk.squeeze([0, 100, 1000, 3000, 5000][below(5) as usize]);
                    is_squeezed = true;
                }
                6 => desk.open(),
                7 | 8 => {
                    let [charged, due] = desk.correct(below(desk.ticks), below(20) as f64 / 8.0);
                    assert_eq!(charged, due, "{at}");
                    after_squeeze += u32::from(is_squeezed);
                    desk.save();
                }
                _ if below(2) == 0 => desk.refute(),
                _ => {
                    desk.copy();
                    desk.squeeze(1000);
                    desk.open();
                }
            }
            if act > 1 && below(2) == 0 {
                desk.open();
            }
            desk.check(&at);
        }
    }
    assert!(after_squeeze > 10, "{after_squeeze}");
}
