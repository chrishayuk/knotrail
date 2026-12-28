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
use logged::{bring_back, seen, Bits, Pupil, PROMPT, WAITS};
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
    /// A desk at a backup of this one.
    fn backup(&self) -> Self {
        let scratch = Scratch::new();
        let mut repo = self.repo.backup(&scratch.0.join("graph")).unwrap();
        Self {
            store: repo.load(Verify::OnRead).unwrap(),
            sessions: Arc::new(Sessions::of(&mut repo, Bits, 1 << 24).unwrap()),
            first: self.first,
            scratch,
            repo,
        }
    }
    fn begun(&self) -> Evolution<Pupil> {
        let graph = Graph::open(&self.store, self.first).unwrap();
        Evolution::new(Pupil::default(), &graph, LIMITS).unwrap()
    }
    fn opened(&mut self) -> Evolution<Pupil> {
        let (sessions, ops) = (self.sessions.clone(), Pupil::default());
        let opened = sessions.open_evolution(&self.repo, NAME, ops, &mut self.store, LIMITS);
        opened.unwrap().unwrap()
    }
    fn file(&self) -> PathBuf {
        self.scratch.0.join("graph")
    }
    fn learned(&mut self) -> Evolution<Pupil> {
        let mut evolution = self.begun();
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
        assert!(commits(&self.opened()) == graphs, "{at}");
        let log = self.sessions.log(&self.repo, NAME).unwrap().unwrap();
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
    let mut evolution = desk.begun();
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
/// Training in rounds that each go on from what the last one learned.
#[test]
fn rounds_that_begin_where_the_last_one_ended_are_saved_whole() {
    for (rounds, branch) in [(3, None), (3, Some("learned")), (10, None)] {
        let at = format!("{rounds} rounds, branch {branch:?}");
        let mut desk = Desk::new();
        let sessions = desk.sessions.clone();
        let mut evolution = desk.begun();
        desk.observe(&mut evolution, VALUES[0]);
        let save = |desk: &mut Desk, evolution: &mut Evolution<Pupil>| {
            let saved = sessions.save_evolution_on(&mut desk.repo, NAME, branch, evolution);
            saved.unwrap_or_else(|e| panic!("{at}: {e}"));
        };
        save(&mut desk, &mut evolution);
        for round in 0..rounds {
            for value in &VALUES[1..] {
                desk.observe(&mut evolution, value + f64::from(round) / 8.0);
            }
            let newest = evolution.session().revision();
            evolution.rebase(&mut desk.store, newest).unwrap();
            save(&mut desk, &mut evolution);
        }
        let mut backup = desk.backup();
        backup.check(&commits(&evolution), &format!("{at}, backup"));
        desk.check(&commits(&evolution), &at);
        // An early correction reads and derives every graph again.
        for desk in [&mut desk, &mut backup] {
            let mut opened = desk.opened();
            for (tick, value) in [(2, 0.625), (0, 1.75), (1, 0.875)] {
                let value = Some(value);
                opened
                    .intervene(&mut desk.store, tick, PROMPT, value)
                    .unwrap();
            }
            desk.observe(&mut opened, 1.25);
            opened.settle(&desk.store).unwrap();
            bring_back(&mut opened, &desk.store);
            desk.save(&mut opened).unwrap();
            desk.check(&commits(&opened), &at);
            let mut again = desk.opened();
            again.settle(&desk.store).unwrap();
            bring_back(&mut again, &desk.store);
            seen(again.session()).assert_same_but_unknown(&seen(opened.session()), &|| at.clone());
        }
    }
}
/// A refused save wrote nothing, so the next one still has to write everything.
#[test]
fn a_refused_save_forgets_no_commit() {
    let mut desk = Desk::new();
    let mut evolution = desk.learned();
    let newest = evolution.session().revision();
    evolution.rebase(&mut desk.store, newest).unwrap();
    let tight = Sessions::of(&mut desk.repo, Bits, 1 << 24).unwrap();
    let tight = tight.with_most_written(1);
    let refused = tight.save_evolution(&mut desk.repo, NAME, &mut evolution);
    assert!(refused.is_err());
    desk.observe(&mut evolution, 1.25);
    let newest = evolution.session().revision();
    evolution.rebase(&mut desk.store, newest).unwrap();
    desk.save(&mut evolution).unwrap();
    desk.check(&commits(&evolution), "after a refusal");
}
/// Other corrections before the save, one of them of a result that proposes edits.
#[test]
fn a_rebase_among_corrections_is_saved_whole() {
    const LEARNER: u64 = 4;
    for is_back in [false, true] {
        let mut desk = Desk::new();
        let mut evolution = desk.learned();
        let store = &mut desk.store;
        evolution.intervene(store, 1, LEARNER, Some(0.5)).unwrap();
        let newest = evolution.session().revision();
        evolution.rebase(store, newest).unwrap();
        evolution.intervene(store, 3, LEARNER, Some(0.25)).unwrap();
        if is_back {
            // Nothing runs on that base any more, and the log still names it.
            evolution.rebase(store, desk.first).unwrap();
        }
        desk.save(&mut evolution).unwrap();
        desk.check(&commits(&evolution), &format!("back: {is_back}"));
    }
}
/// What somebody else prepared is only in the store, and this has no copy to write.
#[test]
fn a_base_from_elsewhere_has_to_be_in_the_file() {
    let is_refused = |saved: Result<(), Failed>, wanted: Pin| match saved {
        Err(Failed::Unpublished(pin)) => assert_eq!(pin, wanted),
        saved => panic!("{saved:?}"),
    };
    // A commit that another evolution learned.
    let mut desk = Desk::new();
    let mut other = desk.learned();
    let theirs = commits(&other)[4];
    let mut evolution = desk.begun();
    desk.observe(&mut evolution, 0.75);
    evolution.rebase(&mut desk.store, theirs).unwrap();
    is_refused(desk.save(&mut evolution), theirs);
    let sessions = desk.sessions.clone();
    let saved = sessions.save_evolution(&mut desk.repo, "other", &mut other);
    saved.unwrap();
    desk.save(&mut evolution).unwrap();
    desk.check(&commits(&evolution), "learned by another one");
    // A merge of what this one learned with a branch.
    let mut desk = Desk::new();
    let put = |id| Edit::PutNode(id, learning::body("Sum", 0.0));
    let side = commit(&desk.store, &[desk.first], &[put(50)]).unwrap();
    let side_pin = side.clone().admit(&mut desk.store).unwrap();
    let mut evolution = desk.learned();
    let newest = evolution.session().revision();
    let merged = commit(&desk.store, &[newest, side_pin], &[put(50)]).unwrap();
    let merged_pin = merged.clone().admit(&mut desk.store).unwrap();
    let sessions = desk.sessions.clone();
    let mut early = desk.learned();
    evolution.rebase(&mut desk.store, merged_pin).unwrap();
    is_refused(desk.save(&mut evolution), merged_pin);
    // Neither can it be published before both of its parents.
    assert!(desk.repo.publish("learned", &merged, &[]).is_err());
    let saved = sessions.save_evolution_on(&mut desk.repo, "early", Some("learned"), &mut early);
    saved.unwrap();
    assert!(desk.repo.publish("learned", &merged, &[]).is_err());
    desk.repo.branch("side", "base").unwrap();
    desk.repo.publish("side", &side, &[]).unwrap();
    desk.repo.publish("learned", &merged, &[]).unwrap();
    desk.save(&mut evolution).unwrap();
    desk.check(&commits(&evolution), "a merge");
}
