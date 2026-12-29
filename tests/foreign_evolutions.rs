#![cfg(all(feature = "compute", feature = "sqlite"))]
#![allow(unexpected_cfgs)]
//! An evolution that was learned again after a refutation, and then v0.9.0 saved another one
//! in the same file that had other values for the same causes. It put them in the place of
//! the shared results, and the rows of the first one still named that place. Opened with
//! them, it would learn wrong graphs at the next tick and call them unquestioned.
//!
//! `tests/data/evolved-0.9.0.db` was made by this file:
//! `FILE=... cargo test --all-features --test foreign_evolutions -- --ignored`, and then the
//! same in the released v0.9.0 with `RUSTFLAGS="--cfg v09"`.
#[allow(dead_code)]
mod learning;
#[allow(dead_code)]
mod logged;
#[path = "saved/scratch.rs"]
#[allow(dead_code)]
mod scratch;

use knotrail::{compute::*, ordered2::*};
use learning::{base, LIMITS};
use logged::{Bits, Pupil, PROMPT, WAITS};
use std::{
    env,
    path::Path,
    sync::{atomic::Ordering::Relaxed, Arc},
};

const NAME: &str = "main";
const ROOMY: u64 = 1 << 24;
const VALUES: [f64; 4] = [1.0, 0.5, 0.375, 0.25];
/// Results that differ from the right ones although their causes are the same.
const WRONG: u64 = 1;

struct Desk {
    repo: Repository,
    store: Store<'static>,
    sessions: Arc<Sessions<Bits>>,
}
fn pupil(drift: u64) -> Pupil {
    let ops = Pupil::default();
    ops.drift.store(drift, Relaxed);
    ops
}
impl Desk {
    fn open(file: &Path) -> Self {
        let mut repo = Repository::open(file, Durability::System).unwrap();
        Self {
            store: repo.load(Verify::OnRead).unwrap(),
            sessions: Arc::new(Sessions::of(&mut repo, Bits, ROOMY).unwrap()),
            repo,
        }
    }
    fn evolution(&mut self, drift: u64) -> Evolution<Pupil> {
        let first = self.repo.head("base").unwrap().unwrap();
        let graph = Graph::open(&self.store, first).unwrap();
        let mut evolution = Evolution::new(pupil(drift), &graph, LIMITS).unwrap();
        for value in VALUES {
            let values = [(PROMPT, value), (WAITS, 1.0)];
            evolution.observe(&mut self.store, values).unwrap();
        }
        evolution.settle(&self.store).unwrap();
        evolution
    }
    fn save(&mut self, name: &str, evolution: &mut Evolution<Pupil>) {
        let sessions = self.sessions.clone();
        let saved = sessions.save_evolution(&mut self.repo, name, evolution);
        // Where an older version wrote behind a refutation, somebody has to drop that first.
        // Then the same session is saved.
        let is_refused = |why: &tables::Failed| why.to_string().contains("forget_results");
        if saved.as_ref().is_err_and(is_refused) {
            sessions.forget_results(&mut self.repo).unwrap();
            sessions
                .save_evolution(&mut self.repo, name, evolution)
                .unwrap();
        } else {
            saved.unwrap();
        }
    }
}
/// The released version runs the broken operation and knows of no refutation.
#[cfg(v09)]
#[test]
#[ignore = "makes the file"]
fn make() {
    let file = env::var_os("FILE").expect("a file");
    let mut desk = Desk::open(Path::new(&file));
    let mut late = desk.evolution(WRONG);
    desk.save("late", &mut late);
}
/// All of a file by the released version: an evolution that learned from wrong results, and
/// then a receipt that shows it in another one. `FILE=... cargo test ... make_refuted`.
#[cfg(v09)]
#[test]
#[ignore = "makes the file"]
fn make_refuted() {
    let file = env::var_os("FILE").expect("a file");
    let file = Path::new(&file);
    let mut repo = Repository::create(file, Durability::System).unwrap();
    let first = commit(&Store::new(), &[], &base(0.0)).unwrap();
    repo.publish("base", &first, &[]).unwrap();
    drop(repo);
    let mut desk = Desk::open(file);
    let mut misled = desk.evolution(WRONG);
    desk.save(NAME, &mut misled);
    // Its graphs are right, and one result is not.
    let mut other = desk.evolution(0);
    other.release(&desk.store, 3).unwrap();
    other.session().operations().drift.store(WRONG, Relaxed);
    other.settle(&desk.store).unwrap();
    desk.save("other", &mut other);
    let checkpoint = other.checkpoint(&desk.store, &Bits).unwrap();
    let sessions = desk.sessions.clone();
    sessions
        .save_evolution_checkpoint(&mut desk.repo, "other", &mut other, &checkpoint)
        .unwrap();
    let log = sessions.log(&desk.repo, "other").unwrap().unwrap();
    let entry = log.entries().last().unwrap().number();
    let mut store = desk.repo.load(Verify::OnRead).unwrap();
    let free = Budget::UNLIMITED;
    let receipt = log.verify_evolution(entry, pupil(0), &Bits, &mut store, LIMITS, free);
    let receipt = receipt.unwrap();
    assert!(receipt.finding.is_some());
    assert_eq!(other.admit(&receipt), Ok(true));
    desk.save("other", &mut other);
}
#[cfg(not(v09))]
mod now {
    use super::*;
    use crate::{logged::seen, scratch::Scratch};
    use std::fs;

    const EVOLVED: &[u8] = include_bytes!("data/evolved-0.9.0.db");

    fn opened(desk: &mut Desk, name: &str) -> Evolution<Pupil> {
        desk.store = desk.repo.load(Verify::OnRead).unwrap();
        let (sessions, store) = (desk.sessions.clone(), &mut desk.store);
        let opened = sessions.open_evolution(&desk.repo, name, pupil(0), store, LIMITS);
        opened.unwrap().unwrap()
    }
    /// One that learned from wrong results, a refutation, and learning again.
    #[test]
    #[ignore = "makes the file"]
    fn make() {
        let file = env::var_os("FILE").expect("a file");
        let file = Path::new(&file);
        let mut repo = Repository::create(file, Durability::System).unwrap();
        let first = commit(&Store::new(), &[], &base(0.0)).unwrap();
        repo.publish("base", &first, &[]).unwrap();
        drop(repo);
        let mut desk = Desk::open(file);
        let mut misled = desk.evolution(WRONG);
        desk.save(NAME, &mut misled);
        let mut other = desk.evolution(WRONG);
        desk.save("other", &mut other);
        let checkpoint = other.checkpoint(&desk.store, &Bits).unwrap();
        let sessions = desk.sessions.clone();
        sessions
            .save_evolution_checkpoint(&mut desk.repo, "other", &mut other, &checkpoint)
            .unwrap();
        let log = sessions.log(&desk.repo, "other").unwrap().unwrap();
        let entry = log.entries().last().unwrap().number();
        let mut store = desk.repo.load(Verify::OnRead).unwrap();
        let free = Budget::UNLIMITED;
        let receipt = log.verify_evolution(entry, pupil(0), &Bits, &mut store, LIMITS, free);
        let receipt = receipt.unwrap();
        assert!(receipt.finding.is_some());
        assert_eq!(other.admit(&receipt), Ok(true));
        desk.save("other", &mut other);
        let mut cured = opened(&mut desk, NAME);
        assert_eq!(cured.trust(), Trust::Doubtful);
        while !cured.learn_again(&mut desk.store).unwrap().is_complete() {}
        desk.save(NAME, &mut cured);
        assert_eq!(cured.trust(), Trust::Unquestioned);
    }
    /// No table of this version is there, and the log alone says it.
    #[test]
    fn a_refutation_that_only_the_old_version_saved_is_known() {
        const REFUTED: &str = "tests/data/refuted-0.9.0.db";
        let scratch = Scratch::new();
        let file = scratch.0.join("graph");
        fs::copy(REFUTED, &file).unwrap();
        let mut desk = Desk::open(&file);
        let right = desk.evolution(0);
        let commits = |evolution: &Evolution<Pupil>| -> Vec<_> {
            let session = evolution.session();
            let ticks = (0..session.ticks()).map(|tick| session.revision_at(tick));
            ticks.chain([Some(session.revision())]).collect()
        };
        assert_eq!(opened(&mut desk, "other").trust(), Trust::Doubtful);
        let mut misled = opened(&mut desk, NAME);
        assert_eq!(misled.trust(), Trust::Doubtful);
        assert!(commits(&misled) != commits(&right));
        while !misled.learn_again(&mut desk.store).unwrap().is_complete() {}
        desk.save(NAME, &mut misled);
        let again = opened(&mut desk, NAME);
        assert_eq!(again.trust(), Trust::Unquestioned);
        assert!(commits(&again) == commits(&right));
        Repository::check_sessions(&file).unwrap();
    }
    #[test]
    fn a_cured_evolution_learns_nothing_from_results_that_were_replaced() {
        let scratch = Scratch::new();
        let file = scratch.0.join("graph");
        fs::write(&file, EVOLVED).unwrap();
        let mut desk = Desk::open(&file);
        let mut right = desk.evolution(0);
        let mut cured = opened(&mut desk, NAME);
        assert_eq!(cured.trust(), Trust::Unquestioned);
        let at = || "after opening".to_string();
        seen(cured.session()).assert_part_of(&seen(right.session()), &at);
        // The next tick learns from the ones before.
        for value in [0.75, 0.125] {
            for evolution in [&mut right, &mut cured] {
                let values = [(PROMPT, value), (WAITS, 1.0)];
                evolution.observe(&mut desk.store, values).unwrap();
            }
            assert_eq!(cured.session().revision(), right.session().revision());
        }
        desk.save(NAME, &mut cured);
        let mut again = opened(&mut desk, NAME);
        assert_eq!(again.trust(), Trust::Unquestioned);
        again.settle(&desk.store).unwrap();
        assert_eq!(seen(again.session()), seen(right.session()));
        Repository::check_sessions(&file).unwrap();
    }
}
