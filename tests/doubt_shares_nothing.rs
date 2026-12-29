#![cfg(all(feature = "compute", feature = "sqlite"))]
//! An evolution that nothing vouches for shares no result, not even with the save that finds
//! that out. In v0.10.0 and v0.10.1 that save did. Then an evolution with the right operations,
//! in doubt at no time, could learn wrong graphs from them without a word.
//!
//! `tests/data/shared-*-0.10.1.db` were made by this file in the released v0.10.1:
//! `FILES=... cargo test --all-features --test doubt_shares_nothing -- --ignored`. For the
//! mixed one this version wrote everything before the first save of the broken evolution.
#[allow(dead_code)]
mod learning;
#[allow(dead_code)]
mod logged;
#[path = "saved/scratch.rs"]
#[allow(dead_code)]
mod scratch;

use knotrail::{compute::*, ordered2::*, Pin};
use learning::{base, LIMITS};
use logged::{bring_back, seen, Bits, Pupil, Seen, PROMPT, WAITS};
use rusqlite::Connection;
use scratch::Scratch;
use std::{
    collections::BTreeMap,
    env, fs,
    path::{Path, PathBuf},
    sync::{atomic::Ordering::Relaxed, Arc},
};

const ROOMY: u64 = 1 << 24;
const FREE: Budget = Budget::UNLIMITED;
const VALUES: [f64; 3] = [0.25, 1.0, 0.5];
/// Added to every sum by the broken operation, under the same version.
const WRONG: u64 = 1;
/// In it a result is found to be wrong.
const REFUTED: &str = "refuted";
/// The broken one, which nobody told of that.
const BROKEN: &str = "broken";
/// Has the right operations, was told, and is empty when the broken one is saved.
const INNOCENT: &str = "innocent";

fn pupil(drift: u64) -> Pupil {
    let ops = Pupil::default();
    ops.drift.store(drift, Relaxed);
    ops
}
fn first() -> Commit {
    commit(&Store::new(), &[], &base(0.0)).unwrap()
}
fn new(store: &Store<'_>, drift: u64) -> Evolution<Pupil> {
    let graph = Graph::open(store, first().pin()).unwrap();
    Evolution::new(pupil(drift), &graph, LIMITS).unwrap()
}
fn learn(evolution: &mut Evolution<Pupil>, store: &mut Store<'_>, values: &[f64]) {
    for value in values {
        let values = [(PROMPT, *value), (WAITS, 1.0)];
        evolution.observe(store, values).unwrap();
    }
    evolution.settle(store).unwrap();
}
/// What one learns that never met a wrong result.
fn right() -> Seen {
    let mut store = Store::new();
    first().admit(&mut store).unwrap();
    let mut evolution = new(&store, 0);
    learn(&mut evolution, &mut store, &VALUES);
    seen(evolution.session())
}
struct Desk {
    file: PathBuf,
    repo: Repository,
    store: Store<'static>,
    sessions: Arc<Sessions<Bits>>,
}
impl Desk {
    fn open(file: &Path) -> Self {
        let mut repo = Repository::open(file, Durability::System).unwrap();
        let sessions = Arc::new(Sessions::of(&mut repo, Bits, ROOMY).unwrap());
        Self {
            file: file.into(),
            store: repo.load(Verify::OnRead).unwrap(),
            repo,
            sessions,
        }
    }
    fn save(&mut self, name: &str, evolution: &mut Evolution<Pupil>) {
        let saved = self
            .sessions
            .save_evolution(&mut self.repo, name, evolution);
        saved.unwrap();
    }
    fn evolution(&mut self, name: &str) -> Evolution<Pupil> {
        self.store = self.repo.load(Verify::OnRead).unwrap();
        let (sessions, store) = (self.sessions.clone(), &mut self.store);
        let opened = sessions.open_evolution(&self.repo, name, pupil(0), store, LIMITS);
        opened.unwrap().unwrap()
    }
    /// One result was found to be wrong, and there is an empty evolution that was told.
    fn refuted(file: &Path) -> Self {
        let mut repo = Repository::create(file, Durability::System).unwrap();
        repo.publish("base", &first(), &[]).unwrap();
        drop(repo);
        let mut desk = Self::open(file);
        let mut one = new(&desk.store, WRONG);
        learn(&mut one, &mut desk.store, &[2.0]);
        desk.save(REFUTED, &mut one);
        let checkpoint = one.checkpoint(&desk.store, &Bits).unwrap();
        let sessions = desk.sessions.clone();
        sessions
            .save_evolution_checkpoint(&mut desk.repo, REFUTED, &mut one, &checkpoint)
            .unwrap();
        let log = sessions.log(&desk.repo, REFUTED).unwrap().unwrap();
        let entry = log.entries().last().unwrap().number();
        let store = &mut desk.store;
        let receipt = log.verify_evolution(entry, pupil(0), &Bits, store, LIMITS, FREE);
        let receipt = receipt.unwrap();
        assert!(receipt.finding.is_some());
        assert_eq!(one.admit(&receipt), Ok(true));
        desk.save(REFUTED, &mut one);
        let mut innocent = new(&desk.store, 0);
        sessions.begin_evolution(&desk.repo, &mut innocent).unwrap();
        desk.save(INNOCENT, &mut innocent);
        desk
    }
    /// The broken one is saved for the first time.
    fn save_broken(&mut self) {
        let mut broken = new(&self.store, WRONG);
        learn(&mut broken, &mut self.store, &VALUES);
        self.save(BROKEN, &mut broken);
        assert_eq!(broken.trust(), Trust::Doubtful);
    }
    fn mend(&mut self, name: &str) -> Evolution<Pupil> {
        let mut evolution = self.evolution(name);
        while !evolution
            .learn_again(&mut self.store)
            .unwrap()
            .is_complete()
        {}
        self.save(name, &mut evolution);
        assert_eq!(evolution.trust(), Trust::Unquestioned);
        evolution
    }
    /// The identity of each saved result by its cause.
    fn results(&self) -> BTreeMap<Pin, Pin> {
        let db = Connection::open(&self.file).unwrap();
        let mut find = db
            .prepare("SELECT cause,identity FROM knotrail_result")
            .unwrap();
        let rows = find.query_map([], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
        rows.map(Result::unwrap).collect()
    }
    fn is_right(&self, evolution: &mut Evolution<Pupil>) {
        evolution.settle(&self.store).unwrap();
        bring_back(evolution, &self.store);
        let (is, right) = (seen(evolution.session()), right());
        assert_eq!(is.graphs, right.graphs);
        assert_eq!(is, right);
    }
}
fn scratch() -> (Scratch, PathBuf) {
    let scratch = Scratch::new();
    let file = scratch.0.join("graph");
    (scratch, file)
}
/// **The save that finds out that nothing vouches for an evolution shares nothing of it.**
#[test]
fn the_save_that_finds_the_doubt_shares_nothing() {
    let (_scratch, file) = scratch();
    let mut desk = Desk::refuted(&file);
    assert!(desk.results().is_empty());
    desk.save_broken();
    assert_eq!(desk.results().len(), 0);
}
/// The same if it was told and something else was found to be wrong before its first save.
#[test]
fn one_that_was_told_too_early_shares_nothing() {
    let (_scratch, file) = scratch();
    let mut desk = Desk::refuted(&file);
    let mut broken = new(&desk.store, WRONG);
    let sessions = desk.sessions.clone();
    sessions.begin_evolution(&desk.repo, &mut broken).unwrap();
    learn(&mut broken, &mut desk.store, &VALUES);
    // Another one is refuted meanwhile.
    let mut other = new(&desk.store, WRONG);
    learn(&mut other, &mut desk.store, &[3.0]);
    desk.save("another", &mut other);
    let checkpoint = other.checkpoint(&desk.store, &Bits).unwrap();
    sessions
        .save_evolution_checkpoint(&mut desk.repo, "another", &mut other, &checkpoint)
        .unwrap();
    let log = sessions.log(&desk.repo, "another").unwrap().unwrap();
    let entry = log.entries().last().unwrap().number();
    let store = &mut desk.store;
    let receipt = log.verify_evolution(entry, pupil(0), &Bits, store, LIMITS, FREE);
    other.admit(&receipt.unwrap()).unwrap();
    desk.save("another", &mut other);
    desk.save(BROKEN, &mut broken);
    assert_eq!(broken.trust(), Trust::Doubtful);
    assert_eq!(desk.results().len(), 0);
}
/// **Nobody learns wrong graphs from it.** The innocent one has the right operations.
#[test]
fn an_innocent_evolution_learns_the_right_graphs() {
    let (_scratch, file) = scratch();
    let mut desk = Desk::refuted(&file);
    desk.save_broken();
    let mut innocent = desk.evolution(INNOCENT);
    learn(&mut innocent, &mut desk.store, &VALUES);
    assert_eq!(innocent.trust(), Trust::Unquestioned);
    desk.is_right(&mut innocent);
}
/// Learned again means that nothing from before is used any more.
#[test]
fn learned_again_it_serves_none_of_its_old_results() {
    let (_scratch, file) = scratch();
    let mut desk = Desk::refuted(&file);
    desk.save_broken();
    let mut mended = desk.mend(BROKEN);
    desk.is_right(&mut mended);
    let mut again = desk.evolution(BROKEN);
    desk.is_right(&mut again);
}

const SHARED: &str = "shared-0.10.1.db";
const AGAIN: &str = "shared-again-0.10.1.db";
const MIXED: &str = "shared-mixed-0.10.1.db";

fn from_data(name: &str) -> (Scratch, Desk) {
    let (scratch, file) = scratch();
    fs::copy(Path::new("tests/data").join(name), &file).unwrap();
    let desk = Desk::open(&file);
    assert!(!desk.results().is_empty(), "{name}");
    (scratch, desk)
}
/// What v0.10.1 shared from it is used by nobody, whoever comes first, and the next save drops
/// all of it.
#[test]
fn what_an_older_version_shared_is_not_used() {
    for name in [SHARED, AGAIN] {
        let (_scratch, mut desk) = from_data(name);
        let wrong = desk.results();
        let mut innocent = desk.evolution(INNOCENT);
        if innocent.trust() == Trust::Unquestioned {
            learn(&mut innocent, &mut desk.store, &VALUES);
            desk.is_right(&mut innocent);
            desk.save(INNOCENT, &mut innocent);
        }
        let mut broken = desk.evolution(BROKEN);
        if broken.trust() == Trust::Doubtful {
            broken = desk.mend(BROKEN);
        }
        desk.is_right(&mut broken);
        desk.save(BROKEN, &mut broken);
        let right = {
            let (_scratch, file) = scratch();
            let mut desk = Desk::refuted(&file);
            let mut one = desk.evolution(INNOCENT);
            learn(&mut one, &mut desk.store, &VALUES);
            desk.save(INNOCENT, &mut one);
            desk.results()
        };
        let now = desk.results();
        let differs = |(cause, identity): (&Pin, &Pin)| {
            right.get(cause).is_some_and(|right| right != identity)
        };
        assert!(wrong.iter().any(differs), "{name}");
        assert!(!now.iter().any(differs), "{name}");
        assert!(now.keys().all(|cause| right.contains_key(cause)), "{name}");
    }
}
/// v0.10.1 shared results of a doubtful one in a file whose results this version dropped. The
/// file does not say so by its count, but one that is in doubt holds no rows.
#[test]
fn rows_of_a_doubtful_one_end_all_shared_results() {
    let (_scratch, mut desk) = from_data(MIXED);
    let mut broken = desk.mend(BROKEN);
    desk.is_right(&mut broken);
    desk.save(BROKEN, &mut broken);
    let mut innocent = desk.evolution(INNOCENT);
    learn(&mut innocent, &mut desk.store, &VALUES);
    desk.is_right(&mut innocent);
}
/// Run in v0.10.1. With MIXED it takes a file that this version left with `REFUTED`.
#[test]
#[ignore = "makes the files"]
fn make() {
    let dir = PathBuf::from(env::var("FILES").unwrap());
    let mixed = dir.join(MIXED);
    if env::var("BEGIN").is_ok() {
        drop(Desk::refuted(&mixed));
        return;
    }
    for name in [SHARED, AGAIN] {
        let mut desk = Desk::refuted(&dir.join(name));
        desk.save_broken();
        if name == AGAIN {
            desk.mend(BROKEN);
        }
    }
    Desk::open(&mixed).save_broken();
}
