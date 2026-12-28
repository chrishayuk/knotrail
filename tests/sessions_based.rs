#![cfg(all(feature = "compute", feature = "sqlite"))]
//! A rebase on a commit that the evolution learned itself. No tick may have run on what
//! that commit builds on any more, and a save has to write it all the same.
#[allow(dead_code)]
mod learning;
#[allow(dead_code)]
mod logged;
#[path = "saved/scratch.rs"]
mod scratch;

use knotrail::{
    compute::{tables::Failed, *},
    ordered2::*,
    Pin,
};
use learning::{base, LIMITS};
use logged::{Bits, Pupil, PROMPT, WAITS};
use scratch::Scratch;
use std::{path::PathBuf, sync::Arc};

const NAME: &str = "main";
const VALUES: [f64; 5] = [1.0, 0.5, 0.375, 0.25, 2.0];

struct Desk {
    scratch: Scratch,
    repo: Repository,
    store: Store<'static>,
    sessions: Arc<Sessions<Bits>>,
    first: Pin,
}
impl Desk {
    fn new() -> Self {
        let scratch = Scratch::new();
        let mut repo = Repository::create(&scratch.0.join("graph"), Durability::System).unwrap();
        let first = commit(&Store::new(), &[], &base(0.0)).unwrap();
        repo.publish("base", &first, &[]).unwrap();
        Self {
            store: repo.load(Verify::OnRead).unwrap(),
            sessions: Arc::new(Sessions::of(&mut repo, Bits, 1 << 24).unwrap()),
            first: first.pin(),
            scratch,
            repo,
        }
    }
    fn file(&self) -> PathBuf {
        self.scratch.0.join("graph")
    }
    fn learned(&mut self) -> Evolution<Pupil> {
        let graph = Graph::open(&self.store, self.first).unwrap();
        let mut evolution = Evolution::new(Pupil::default(), &graph, LIMITS).unwrap();
        for value in VALUES {
            self.observe(&mut evolution, value);
        }
        evolution
    }
    fn observe(&mut self, evolution: &mut Evolution<Pupil>, value: f64) {
        let values = [(PROMPT, value), (WAITS, 1.0)];
        evolution.observe(&mut self.store, values).unwrap();
    }
    fn save(&mut self, evolution: &mut Evolution<Pupil>) -> Result<(), Failed> {
        let sessions = self.sessions.clone();
        sessions.save_evolution(&mut self.repo, NAME, evolution)
    }
    /// The file is whole, and gives back these graphs by its rows and by its log.
    fn check(&mut self, graphs: &[Pin], at: &str) {
        Repository::check_sessions(&self.file()).unwrap_or_else(|e| panic!("{at}: {e}"));
        let whole = self.repo.load(Verify::Now).unwrap();
        self.repo
            .compact(&whole, &[], 1 << 20)
            .unwrap_or_else(|e| panic!("{at}: {e}"));
        self.store = self.repo.load(Verify::Now).unwrap();
        let (sessions, ops) = (self.sessions.clone(), Pupil::default());
        let opened = sessions.open_evolution(&self.repo, NAME, ops, &mut self.store, LIMITS);
        assert!(commits(&opened.unwrap().unwrap()) == graphs, "{at}");
        let log = sessions.log(&self.repo, NAME).unwrap().unwrap();
        let mut store = self.repo.load(Verify::Now).unwrap();
        let (ops, free) = (Pupil::default(), Budget::UNLIMITED);
        let made = log.evolution(ops, &Bits, &mut store, LIMITS, free);
        let made = made.unwrap_or_else(|e| panic!("{at}: {e}"));
        assert!(commits(&made) == graphs, "{at}");
    }
}
fn commits(evolution: &Evolution<Pupil>) -> Vec<Pin> {
    let session = evolution.session();
    let ticks = (0..session.ticks()).map(|tick| session.revision_at(tick).unwrap());
    ticks.chain([session.revision()]).collect()
}
#[test]
fn a_rebase_on_what_was_learned_is_saved_whole() {
    for is_saved in [false, true] {
        for tick in 0..=VALUES.len() {
            for goes_on in [false, true] {
                let at = format!("saved first: {is_saved}, tick {tick}, goes on: {goes_on}");
                let mut desk = Desk::new();
                let mut evolution = desk.learned();
                if is_saved {
                    desk.save(&mut evolution).unwrap();
                }
                let base = commits(&evolution)[tick];
                evolution.rebase(&mut desk.store, base).unwrap();
                if goes_on {
                    desk.observe(&mut evolution, 1.25);
                }
                desk.save(&mut evolution).unwrap();
                desk.check(&commits(&evolution), &at);
            }
        }
    }
}
/// What a correction replaced before an earlier save was never written. A save that
/// needs it is refused, and names it. Nothing is acknowledged that nobody can read.
#[test]
fn a_rebase_on_what_no_save_wrote_is_refused() {
    let mut desk = Desk::new();
    let graph = Graph::open(&desk.store, desk.first).unwrap();
    let mut evolution = Evolution::new(Pupil::default(), &graph, LIMITS).unwrap();
    let mut learned = vec![];
    for value in VALUES {
        let values = [(PROMPT, value), (WAITS, 1.0)];
        let evolved = evolution.observe(&mut desk.store, values).unwrap();
        learned.extend(evolved.commits);
    }
    let gone = commits(&evolution);
    let store = &mut desk.store;
    evolution.intervene(store, 0, PROMPT, Some(0.75)).unwrap();
    desk.save(&mut evolution).unwrap();
    let kept = commits(&evolution);
    assert!(!kept.contains(&gone[3]));
    evolution.rebase(&mut desk.store, gone[3]).unwrap();
    match desk.save(&mut evolution) {
        Err(Failed::Unpublished(pin)) => assert!(gone.contains(&pin)),
        saved => panic!("{saved:?}"),
    }
    desk.check(&kept, "after the refusal");
    // Whoever kept the commits can publish them. Then it is saved.
    desk.repo.branch("again", "base").unwrap();
    for commit in &learned {
        desk.repo.publish("again", commit, &[]).unwrap();
        if commit.pin() == gone[3] {
            break;
        }
    }
    desk.save(&mut evolution).unwrap();
    desk.check(&commits(&evolution), "with a branch");
}
