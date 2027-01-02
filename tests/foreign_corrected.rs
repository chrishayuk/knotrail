#![cfg(all(feature = "compute", feature = "sqlite"))]
#![allow(unexpected_cfgs)]
//! A corrected evolution that v0.9.0 opened, changed, saved and compacted. It knows nothing
//! of where that one comes from, and leaves what says so alone.
//!
//! `tests/data/corrected-0.9.0.db` was made by this file:
//! `FILE=... cargo test --all-features --test foreign_corrected -- --ignored`, and then the
//! same in the released v0.9.0 with `RUSTFLAGS="--cfg v09"`.
#[allow(dead_code)]
mod learning;
#[allow(dead_code)]
mod logged;
#[path = "saved/scratch.rs"]
#[allow(dead_code)]
mod scratch;

use knotrail::{compute::*, ordered2::*};
use learning::LIMITS;
use logged::{Bits, Pupil, PROMPT, WAITS};
use std::{
    env,
    path::Path,
    sync::{atomic::Ordering::Relaxed, Arc},
};

const OLD: &str = "main";
const NEW: &str = "corrected";
const ROOMY: u64 = 1 << 24;
/// What v0.9.0 observes.
const LATER: f64 = 0.875;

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
    fn opened(&mut self, name: &str) -> Evolution<Pupil> {
        self.store = self.repo.load(Verify::OnRead).unwrap();
        let (sessions, store) = (self.sessions.clone(), &mut self.store);
        let opened = sessions.open_evolution(&self.repo, name, pupil(0), store, LIMITS);
        opened.unwrap().unwrap()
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
    fn observe(&mut self, evolution: &mut Evolution<Pupil>, value: f64) {
        let values = [(PROMPT, value), (WAITS, 1.0)];
        evolution.observe(&mut self.store, values).unwrap();
    }
}
/// The released version goes on with both.
#[cfg(v09)]
#[test]
#[ignore = "makes the file"]
fn make() {
    let file = env::var_os("FILE").expect("a file");
    let mut desk = Desk::open(Path::new(&file));
    let mut one = desk.opened(NEW);
    desk.observe(&mut one, LATER);
    one.settle(&desk.store).unwrap();
    desk.save(NEW, &mut one);
    let mut old = desk.opened(OLD);
    desk.save(OLD, &mut old);
    desk.store = desk.repo.load(Verify::Now).unwrap();
    desk.repo.compact(&desk.store, &[], 1 << 20).unwrap();
    drop((desk.opened(NEW), desk.opened(OLD)));
}
#[cfg(not(v09))]
mod now {
    use super::*;
    use crate::{learning::base, logged::seen, scratch::Scratch};
    use std::{collections::BTreeSet, fs};

    const CORRECTED: &[u8] = include_bytes!("data/corrected-0.9.0.db");
    /// What the compaction by v0.9.0 wrote beside it, and its name behind that of the file.
    const PACK: &[u8] = include_bytes!("data/corrected-0.9.0.pack");
    const PACK_NAME: &str =
        "fe22dfefeee10ff4.92a2be303197da8949cceedd78769d9454d22f70885f402e7c1dacc53769a445.pack";
    const VALUES: [f64; 5] = [1.0, 0.5, 0.375, 0.25, 0.75];

    impl Desk {
        fn begun(&self, drift: u64) -> Evolution<Pupil> {
            let first = self.repo.head("base").unwrap().unwrap();
            let graph = Graph::open(&self.store, first).unwrap();
            Evolution::new(pupil(drift), &graph, LIMITS).unwrap()
        }
        fn right(&mut self) -> Evolution<Pupil> {
            let mut right = self.begun(0);
            for value in VALUES {
                self.observe(&mut right, value);
            }
            right.settle(&self.store).unwrap();
            right
        }
        /// One that was told of all occurrences that only its graphs have.
        fn wrong(
            &mut self,
            drift: u64,
            right: &Evolution<Pupil>,
        ) -> (Evolution<Pupil>, Vec<(u64, u64, Supply)>) {
            let (mut wrong, mut without) = (self.begun(drift), vec![]);
            for (tick, value) in (0..).zip(VALUES) {
                let there = self.ids(right.session().revision_at(tick).unwrap());
                let here = self.ids(wrong.session().revision());
                let only: Vec<u64> = here.difference(&there).copied().collect();
                without.extend(only.iter().map(|id| (tick, *id, Supply::Observation)));
                let values = only.into_iter().map(|id| (id, 0.5));
                let values = values.chain([(PROMPT, value), (WAITS, 1.0)]);
                wrong.observe(&mut self.store, values).unwrap();
            }
            (wrong, without)
        }
        fn ids(&self, pin: knotrail::Pin) -> BTreeSet<u64> {
            let graph = Graph::open(&self.store, pin).unwrap();
            let has = |node: &u64| graph.occurrence(*node).unwrap().is_some();
            logged::seen_ids().filter(has).collect()
        }
    }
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
        let right = desk.right();
        let mut tried = (1..8).map(|drift| desk.wrong(drift, &right));
        let found = tried.find(|(_, without)| without.len() > 1);
        let (mut wrong, without) = found.expect("no wrong graph has occurrences of its own");
        wrong.settle(&desk.store).unwrap();
        desk.save(OLD, &mut wrong);
        let checkpoint = wrong.checkpoint(&desk.store, &Bits).unwrap();
        let sessions = desk.sessions.clone();
        sessions
            .save_evolution_checkpoint(&mut desk.repo, OLD, &mut wrong, &checkpoint)
            .unwrap();
        let log = sessions.log(&desk.repo, OLD).unwrap().unwrap();
        let entry = log.entries().last().unwrap().number();
        let mut store = desk.repo.load(Verify::OnRead).unwrap();
        let free = Budget::UNLIMITED;
        let receipt = log.verify_evolution(entry, pupil(0), &Bits, &mut store, LIMITS, free);
        let receipt = receipt.unwrap();
        assert!(receipt.finding.is_some());
        assert_eq!(wrong.admit(&receipt), Ok(true));
        desk.save(OLD, &mut wrong);
        let store = &mut desk.store;
        let made = sessions.begin_corrected(&desk.repo, OLD, without, pupil(0), store, LIMITS);
        let mut one = made.unwrap().unwrap().evolution;
        one.settle(&desk.store).unwrap();
        desk.save(NEW, &mut one);
        assert_eq!(one.trust(), Trust::Unquestioned);
    }
    #[test]
    fn the_origin_outlives_a_version_that_does_not_know_it() {
        let scratch = Scratch::new();
        let file = scratch.0.join("graph");
        fs::write(&file, CORRECTED).unwrap();
        fs::write(scratch.0.join(format!("graph.{PACK_NAME}")), PACK).unwrap();
        let mut desk = Desk::open(&file);
        let sessions = desk.sessions.clone();
        let origin = sessions.origin(&desk.repo, NEW).unwrap().unwrap();
        assert_eq!(origin.name.as_deref(), Some(OLD));
        assert!(origin.left_out.as_ref().is_some_and(|all| all.len() > 1));
        let log = sessions.log(&desk.repo, OLD).unwrap().unwrap();
        assert_eq!(origin.begin, log.entries()[0].digest());
        // It has every entry that it had, and what was left out can be read there.
        let (number, digest) = origin.last.unwrap();
        assert_eq!(log.entries()[number as usize].digest(), digest);
        for one in origin.left_out.iter().flatten() {
            let supplied = log.supplied(one.tick, one.node, one.supply).unwrap();
            assert_eq!(
                supplied.and_then(|(_, value)| Bits.decode(value)),
                Some(0.5)
            );
        }
        assert_eq!(desk.opened(OLD).trust(), Trust::Doubtful);
        // Nobody says what v0.9.0 took over, so it learns once more. All has a place.
        let mut one = desk.opened(NEW);
        assert_eq!(one.trust(), Trust::Doubtful);
        while !one.learn_again(&mut desk.store).unwrap().is_complete() {}
        desk.save(NEW, &mut one);
        let mut again = desk.opened(NEW);
        assert_eq!(again.trust(), Trust::Unquestioned);
        again.settle(&desk.store).unwrap();
        let mut right = desk.right();
        desk.observe(&mut right, LATER);
        right.settle(&desk.store).unwrap();
        assert_eq!(seen(again.session()), seen(right.session()));
        assert_eq!(sessions.origin(&desk.repo, NEW).unwrap(), Some(origin));
        Repository::check_sessions(&file).unwrap();
    }
}
