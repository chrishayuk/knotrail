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
        let mut evolution = self.evolution();
        for value in VALUES {
            self.observe(&mut evolution, value);
        }
        evolution
    }
    fn evolution(&self) -> Evolution<Pupil> {
        let graph = Graph::open(&self.store, self.first).unwrap();
        Evolution::new(Pupil::default(), &graph, LIMITS).unwrap()
    }
    fn save_as(&mut self, name: &str, evolution: &mut Evolution<Pupil>) -> Result<(), Failed> {
        let sessions = self.sessions.clone();
        sessions.save_evolution(&mut self.repo, name, evolution)
    }
    fn observe(&mut self, evolution: &mut Evolution<Pupil>, value: f64) {
        let values = [(PROMPT, value), (WAITS, 1.0)];
        evolution.observe(&mut self.store, values).unwrap();
    }
    fn save(&mut self, evolution: &mut Evolution<Pupil>) -> Result<(), Failed> {
        self.save_as(NAME, evolution)
    }
    /// The file is whole, and gives back these graphs by its rows and by its log.
    fn check(&mut self, graphs: &[Pin], at: &str) {
        self.check_as(NAME, graphs, at);
    }
    fn check_as(&mut self, name: &str, graphs: &[Pin], at: &str) {
        Repository::check_sessions(&self.file()).unwrap_or_else(|e| panic!("{at}: {e}"));
        let whole = self.repo.load(Verify::Now).unwrap();
        self.repo
            .compact(&whole, &[], 1 << 20)
            .unwrap_or_else(|e| panic!("{at}: {e}"));
        self.store = self.repo.load(Verify::Now).unwrap();
        let (sessions, ops) = (self.sessions.clone(), Pupil::default());
        let opened = sessions.open_evolution(&self.repo, name, ops, &mut self.store, LIMITS);
        assert!(commits(&opened.unwrap().unwrap()) == graphs, "{at}");
        let log = sessions.log(&self.repo, name).unwrap().unwrap();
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
/// Three evolutions that v0.9.0 left without commits: one that was rebased once, one that
/// learned in rounds and does not open there, and one with a verified checkpoint behind
/// what is lacking.
fn taught(desk: &mut Desk) -> Vec<(&'static str, Evolution<Pupil>)> {
    let mut once = desk.learned();
    rebase_on(desk, &mut once, 4);
    desk.save_as("once", &mut once).unwrap();

    let mut rounds = desk.evolution();
    desk.observe(&mut rounds, 1.0);
    desk.save_as("rounds", &mut rounds).unwrap();
    for round in [0.0, 0.125] {
        for value in &VALUES[1..] {
            desk.observe(&mut rounds, value + round);
        }
        let last = rounds.session().ticks() as usize;
        rebase_on(desk, &mut rounds, last);
        desk.save_as("rounds", &mut rounds).unwrap();
    }

    let mut marked = desk.learned();
    rebase_on(desk, &mut marked, 4);
    desk.save_as("marked", &mut marked).unwrap();
    marked.settle(&desk.store).unwrap();
    let checkpoint = marked.checkpoint(&desk.store, &Bits).unwrap();
    let sessions = desk.sessions.clone();
    sessions
        .save_evolution_checkpoint(&mut desk.repo, "marked", &mut marked, &checkpoint)
        .unwrap();
    let log = sessions.log(&desk.repo, "marked").unwrap().unwrap();
    let entry = log.entries().last().unwrap().number();
    let (ops, free) = (Pupil::default(), Budget::UNLIMITED);
    let receipt = log.verify_evolution(entry, ops, &Bits, &mut desk.store, LIMITS, free);
    marked.admit(&receipt.unwrap()).unwrap();
    desk.save_as("marked", &mut marked).unwrap();
    desk.observe(&mut marked, 0.625);
    desk.save_as("marked", &mut marked).unwrap();
    vec![("once", once), ("rounds", rounds), ("marked", marked)]
}
fn rebase_on(desk: &mut Desk, evolution: &mut Evolution<Pupil>, tick: usize) {
    let base = commits(evolution)[tick];
    evolution.rebase(&mut desk.store, base).unwrap();
}
/// `tests/data/left-out-0.9.0.db` is what the released v0.9.0 wrote of [`taught`].
fn left_out() -> Desk {
    let scratch = Scratch::new();
    let file = scratch.0.join("graph");
    std::fs::copy("tests/data/left-out-0.9.0.db", &file).unwrap();
    let checked = Repository::check_sessions(&file).unwrap_err().to_string();
    assert!(checked.contains("that it needs is not there"), "{checked}");
    let mut repo = Repository::open(&file, Durability::System).unwrap();
    let sessions = Arc::new(Sessions::of(&mut repo, Bits, 1 << 24).unwrap());
    let store = repo.load(Verify::Now).unwrap();
    let log = sessions.log(&repo, "once").unwrap().unwrap();
    Desk {
        first: log.entries()[0].commit(),
        scratch,
        repo,
        store,
        sessions,
    }
}
impl Desk {
    fn open(
        &mut self,
        name: &str,
    ) -> Result<Evolution<Pupil>, Unopened<<Pupil as Operations>::Error>> {
        let (sessions, ops) = (self.sessions.clone(), Pupil::default());
        let opened = sessions.open_evolution(&self.repo, name, ops, &mut self.store, LIMITS);
        Ok(opened?.unwrap())
    }
    fn log(&self, name: &str) -> Log {
        self.sessions.log(&self.repo, name).unwrap().unwrap()
    }
    fn digests(&self, name: &str) -> Vec<Pin> {
        self.log(name)
            .entries()
            .iter()
            .map(|entry| entry.digest())
            .collect()
    }
}
/// This version leaves nothing out, whether or not it was opened in between.
#[test]
fn rounds_are_saved_whole() {
    let mut desk = Desk::new();
    let all = taught(&mut desk);
    for (name, right) in &all {
        desk.check_as(name, &commits(right), name);
    }
    for round in 0..3 {
        let mut opened = desk.open("rounds").unwrap();
        for value in &VALUES[1..] {
            desk.observe(&mut opened, value + f64::from(round) / 4.0);
        }
        let last = opened.session().ticks() as usize;
        rebase_on(&mut desk, &mut opened, last);
        desk.save_as("rounds", &mut opened).unwrap();
        desk.check_as("rounds", &commits(&opened), "opened again");
    }
}
/// What the documents of v0.9.0 say about such a file has to work here as well: opening
/// refuses by name and changes nothing, following each log makes the commits again, and
/// compaction writes them. The logs stay as they are.
#[test]
fn what_was_left_out_is_learned_again() {
    let right = taught(&mut Desk::new());
    // The entries read again have no checkpoints. The log of a saved session has.
    for is_read_again in [false, true] {
        for is_saved in [false, true] {
            let mut desk = left_out();
            let names = right.iter().map(|(name, _)| *name);
            let entries: Vec<_> = names.map(|name| desk.digests(name)).collect();
            for (name, _) in &right {
                let refused = desk.open(name).unwrap_err();
                assert!(matches!(refused, Unopened::Lacking(_)), "{refused}");
            }
            for (at, (name, right)) in right.iter().enumerate() {
                let mut log = desk.log(name);
                if is_read_again {
                    let read = log.entries().iter();
                    log = Log::read(read.map(|e| (e.as_bytes().to_vec(), e.digest()))).unwrap();
                }
                let (ops, free) = (Pupil::default(), Budget::UNLIMITED);
                let made = log.evolution(ops, &Bits, &mut desk.store, LIMITS, free);
                let mut made = made.unwrap();
                assert!(commits(&made) == commits(right), "{name}");
                if is_saved {
                    desk.save_as(name, &mut made).unwrap();
                } else if at == 0 {
                    let one = desk.repo.compact(&desk.store, &[], 1 << 20);
                    assert!(one.is_err(), "the others still lack some");
                }
            }
            if !is_saved {
                desk.repo.compact(&desk.store, &[], 1 << 20).unwrap();
            }
            for ((name, right), entries) in right.iter().zip(entries) {
                assert_eq!(desk.digests(name), entries);
                desk.check_as(name, &commits(right), name);
                let mut opened = desk.open(name).unwrap();
                desk.observe(&mut opened, 0.75);
                let store = &mut desk.store;
                opened.intervene(store, 0, PROMPT, Some(0.375)).unwrap();
                desk.save_as(name, &mut opened).unwrap();
                desk.check_as(name, &commits(&opened), name);
            }
        }
    }
}
/// Operations that learn something else make other commits. None of them is taken for what
/// is lacking. A budget that is too small is said to be.
#[test]
fn what_cannot_be_learned_again_is_not_made_up() {
    let mut desk = left_out();
    let log = desk.sessions.log(&desk.repo, "once").unwrap().unwrap();
    let ops = Pupil::default();
    ops.drift.store(1, std::sync::atomic::Ordering::Relaxed);
    let made = log.evolution(ops, &Bits, &mut desk.store, LIMITS, Budget::UNLIMITED);
    let Err(Unmade::Refused { entry: 6, refusal }) = made else {
        panic!("{made:?}");
    };
    assert_eq!(refusal, Refusal::Graph(knotrail::Error::Incomplete));
    let mut small = Budget::UNLIMITED;
    small.physical.operations = 1;
    let made = log.evolution(Pupil::default(), &Bits, &mut desk.store, LIMITS, small);
    let is_named = matches!(
        &made,
        Err(Unmade::Refused {
            refusal: Refusal::Budget(..),
            ..
        })
    );
    assert!(is_named, "{made:?}");
}
