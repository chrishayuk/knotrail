//! Sessions on graphs that an evolution learned from wrong results. Shared by the tests of
//! warnings about bases, here and of the command line.
use crate::{
    learning::{base, LIMITS},
    logged::{Bits, Pupil, PROMPT, WAITS},
    scratch::Scratch,
};
use knotrail::{compute::*, ordered2::*, Pin};
use std::{
    path::{Path, PathBuf},
    sync::{atomic::Ordering::Relaxed, Arc},
};

/// Learned from wrong results, and is still in doubt or was learned again.
pub const MISLED: &str = "misled";
/// Finds out that results were wrong.
pub const FINDER: &str = "finder";
/// Learns nothing.
pub const READER: &str = "reader";
pub const VALUES: [f64; 4] = [1.0, 0.5, 0.375, 0.25];
/// Others than those that the misled one saw, so that nobody learns the same graphs.
const OTHERS: [f64; 4] = [2.0, 0.875, 0.625, 1.5];
/// Results that differ from the right ones although their causes are the same.
pub const WRONG: u64 = 1;
/// More than any history here has.
pub const ROOMY: usize = 1 << 10;

pub struct Desk {
    pub scratch: Scratch,
    pub repo: Repository,
    pub store: Store<'static>,
    pub sessions: Arc<Sessions<Bits>>,
    pub first: Pin,
}
pub fn pupil(drift: u64) -> Pupil {
    let ops = Pupil::default();
    ops.drift.store(drift, Relaxed);
    ops
}
impl Desk {
    pub fn new() -> Self {
        let scratch = Scratch::new();
        let file = scratch.0.join("graph");
        let mut repo = Repository::create(&file, Durability::System).unwrap();
        let first = commit(&Store::new(), &[], &base(0.0)).unwrap();
        repo.publish("base", &first, &[]).unwrap();
        drop(repo);
        Self::at(scratch)
    }
    /// A repository with a branch `base`, in the file `graph` of this directory.
    pub fn at(scratch: Scratch) -> Self {
        let mut repo = Repository::open(&scratch.0.join("graph"), Durability::System).unwrap();
        Self {
            store: repo.load(Verify::OnRead).unwrap(),
            sessions: Arc::new(Sessions::of(&mut repo, Bits, 1 << 24).unwrap()),
            first: repo.head("base").unwrap().unwrap(),
            scratch,
            repo,
        }
    }
    pub fn file(&self) -> PathBuf {
        self.scratch.0.join("graph")
    }
    pub fn reload(&mut self) {
        self.store = self.repo.load(Verify::OnRead).unwrap();
    }
    pub fn learned(&mut self, drift: u64, values: &[f64]) -> Evolution<Pupil> {
        let graph = Graph::open(&self.store, self.first).unwrap();
        let mut evolution = Evolution::new(pupil(drift), &graph, LIMITS).unwrap();
        for value in values {
            observe(self, &mut evolution, *value);
        }
        evolution.settle(&self.store).unwrap();
        evolution
    }
    pub fn save(&mut self, name: &str, evolution: &mut Evolution<Pupil>) {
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
    pub fn evolution(&mut self, name: &str) -> Evolution<Pupil> {
        self.reload();
        let (sessions, store) = (self.sessions.clone(), &mut self.store);
        let opened = sessions.open_evolution(&self.repo, name, pupil(0), store, LIMITS);
        opened.unwrap().unwrap()
    }
    /// The commit that it would run on next.
    pub fn tip(&self, name: &str) -> Pin {
        let row = self.sessions.look(&self.repo, name).unwrap();
        row.unwrap().commit
    }
    /// One evolution learns from wrong results and is saved.
    pub fn mislead(&mut self) -> Pin {
        let mut misled = self.learned(WRONG, &VALUES);
        self.save(MISLED, &mut misled);
        assert_ne!(misled.session().revision(), self.first);
        misled.session().revision()
    }
    /// Another one finds a wrong result of its own.
    pub fn refute(&mut self, name: &str) {
        let mut one = self.learned(WRONG, &OTHERS);
        self.save(name, &mut one);
        let checkpoint = one.checkpoint(&self.store, &Bits).unwrap();
        let sessions = self.sessions.clone();
        sessions
            .save_evolution_checkpoint(&mut self.repo, name, &mut one, &checkpoint)
            .unwrap();
        let log = sessions.log(&self.repo, name).unwrap().unwrap();
        let entry = log.entries().last().unwrap().number();
        let mut store = self.repo.load(Verify::OnRead).unwrap();
        let free = Budget::UNLIMITED;
        let receipt = log.verify_evolution(entry, pupil(0), &Bits, &mut store, LIMITS, free);
        let receipt = receipt.unwrap();
        assert!(receipt.finding.is_some());
        assert_eq!(one.admit(&receipt), Ok(true));
        self.save(name, &mut one);
    }
    /// Learn every graph again and save that.
    pub fn cure(&mut self, name: &str) -> Evolution<Pupil> {
        let mut cured = self.evolution(name);
        assert_eq!(cured.trust(), Trust::Doubtful);
        while !cured.learn_again(&mut self.store).unwrap().is_complete() {}
        self.save(name, &mut cured);
        assert_eq!(cured.trust(), Trust::Unquestioned);
        cured
    }
    /// A session without learning begins on this commit and is saved.
    pub fn read_on(&mut self, name: &str, commit: Pin) -> Session<Pupil> {
        self.reload();
        let graph = Graph::open(&self.store, commit).unwrap();
        let mut session = Session::new(pupil(0), &graph, LIMITS).unwrap();
        session.observe(&graph, [(PROMPT, 1.0)]).unwrap();
        self.save_reader(name, &mut session);
        session
    }
    pub fn save_reader(&mut self, name: &str, session: &mut Session<Pupil>) {
        let sessions = self.sessions.clone();
        let saved = sessions.save(&mut self.repo, name, session);
        // Where an older version wrote behind a refutation, somebody has to drop that first.
        // Then the same session is saved.
        let is_refused = |why: &tables::Failed| why.to_string().contains("forget_results");
        if saved.as_ref().is_err_and(is_refused) {
            sessions.forget_results(&mut self.repo).unwrap();
            sessions.save(&mut self.repo, name, session).unwrap();
        } else {
            saved.unwrap();
        }
    }
    pub fn reader(&mut self, name: &str) -> Session<Pupil> {
        self.reload();
        let sessions = self.sessions.clone();
        let opened = sessions.open(&self.repo, name, pupil(0), &self.store, LIMITS);
        opened.unwrap().unwrap()
    }
    /// What the audit says of one session. None if no result was found to be wrong.
    pub fn audited(&self, name: &str) -> Option<BaseTrust> {
        let all = Repository::check_bases(&self.file(), ROOMY).unwrap();
        all.into_iter().find(|one| one.0 == name).map(|one| one.1)
    }
}
pub fn observe(desk: &mut Desk, evolution: &mut Evolution<Pupil>, value: f64) {
    let values = [(PROMPT, value), (WAITS, 1.0)];
    evolution.observe(&mut desk.store, values).unwrap();
}
/// What a warning names: the base, what was learned, by whom, and who found out.
#[allow(dead_code)]
pub type Named = (Pin, Pin, String, Vec<(String, u64)>);
#[allow(dead_code)]
pub fn named(suspect: &Suspect) -> Named {
    let refuted = suspect.refuted.iter();
    let refuted = refuted.map(|one| (one.session.clone(), one.receipts));
    let (base, learned) = (suspect.base, suspect.learned);
    (base, learned, suspect.session.clone(), refuted.collect())
}
/// Every file beside this one with its bytes, but the index that readers write to.
#[allow(dead_code)]
pub fn bytes(dir: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    let all = std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().path());
    let all = all.filter(|path| !path.to_string_lossy().ends_with("-shm"));
    let mut all: Vec<_> = all
        .map(|path| (path.clone(), std::fs::read(path).unwrap()))
        .collect();
    all.sort();
    all
}
