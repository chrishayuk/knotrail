#![cfg(all(feature = "compute", feature = "sqlite"))]
//! Version 0.9.0 could leave out commits when an evolution was rebased on one that it had
//! learned itself, see `sessions_based.rs`. The log has everything that makes them again.
//! These are the steps in `docs/compute.md`, on a file that 0.9.0 wrote.
#[allow(dead_code)]
mod learning;
#[allow(dead_code)]
mod logged;
#[path = "saved/scratch.rs"]
mod scratch;

use knotrail::{compute::*, ordered2::*, Error, Pin};
use learning::{base, LIMITS};
use logged::{Bits, Pupil, PROMPT, RUNS, WAITS};
use scratch::Scratch;
use std::{
    env, fs,
    path::Path,
    sync::{atomic::Ordering::Relaxed, Arc, Mutex, MutexGuard},
};

/// Written by [`write_the_file`] with version 0.9.0.
const DAMAGED: &str = "tests/data/based-0.9.0.db";
const VALUES: [f64; 4] = [0.5, 0.375, 0.25, 2.0];
const FREE: Budget = Budget::UNLIMITED;
const LIMIT: usize = 1 << 20;
/// Name, first value, so that no two learn the same, rounds that each end with a rebase to
/// the newest commit, and verified checkpoints after them.
type Told = (&'static str, f64, u32, u32);
const ALL: [Told; 3] = [
    ("one round", 1.125, 1, 0),
    ("rounds", 1.0, 3, 0),
    ("marked", 1.75, 1, 2),
];

type Pupils = Evolution<Pupil>;
/// Runs are counted for the whole process.
fn alone() -> MutexGuard<'static, ()> {
    static ONE: Mutex<()> = Mutex::new(());
    ONE.lock().unwrap_or_else(|e| e.into_inner())
}
fn commits(evolution: &Pupils) -> Vec<Pin> {
    let session = evolution.session();
    let ticks = (0..session.ticks()).map(|tick| session.revision_at(tick).unwrap());
    ticks.chain([session.revision()]).collect()
}
fn sessions(repo: &mut Repository) -> Arc<Sessions<Bits>> {
    Arc::new(Sessions::of(repo, Bits, 1 << 24).unwrap())
}
/// Save all of them in a new file. Returns the commits of each.
fn write(file: &Path) -> Vec<Vec<Pin>> {
    let mut repo = Repository::create(file, Durability::System).unwrap();
    let first = commit(&Store::new(), &[], &base(0.0)).unwrap();
    repo.publish("base", &first, &[]).unwrap();
    let sessions = sessions(&mut repo);
    let mut tell = |(name, begins, rounds, marks): Told| {
        let mut store = repo.load(Verify::Now).unwrap();
        let graph = Graph::open(&store, first.pin()).unwrap();
        let mut evolution = Evolution::new(Pupil::default(), &graph, LIMITS).unwrap();
        let observe = |store: &mut Store<'_>, evolution: &mut Pupils, value: f64| {
            let values = [(PROMPT, value), (WAITS, 1.0)];
            evolution.observe(store, values).unwrap();
        };
        observe(&mut store, &mut evolution, begins);
        sessions
            .save_evolution(&mut repo, name, &mut evolution)
            .unwrap();
        for round in 0..rounds {
            for value in VALUES {
                observe(&mut store, &mut evolution, value + f64::from(round) / 8.0);
            }
            let newest = evolution.session().revision();
            evolution.rebase(&mut store, newest).unwrap();
            evolution.settle(&store).unwrap();
            sessions
                .save_evolution(&mut repo, name, &mut evolution)
                .unwrap();
        }
        for _ in 0..marks {
            let checkpoint = evolution.checkpoint(&store, &Bits).unwrap();
            sessions
                .save_evolution_checkpoint(&mut repo, name, &mut evolution, &checkpoint)
                .unwrap();
            let log = sessions.log(&repo, name).unwrap().unwrap();
            let entry = log.standings().unwrap().last().unwrap().entry;
            let mut other = repo.load(Verify::Now).unwrap();
            let ops = Pupil::default();
            let receipt = log.verify_evolution(entry, ops, &Bits, &mut other, LIMITS, FREE);
            assert!(evolution.admit(&receipt.unwrap()).unwrap());
            observe(&mut store, &mut evolution, 0.75);
            sessions
                .save_evolution(&mut repo, name, &mut evolution)
                .unwrap();
        }
        commits(&evolution)
    };
    ALL.map(&mut tell).to_vec()
}
/// Not a test. It has to run with version 0.9.0, where every save here says that it is done.
#[test]
#[ignore = "writes the damaged file"]
fn write_the_file() {
    write(env::var("KNOTRAIL_DAMAGED").unwrap().as_ref());
}
fn opened(repo: &mut Repository, name: &str) -> Result<Vec<Pin>, Unopened<learning::Blown>> {
    let (sessions, mut store) = (sessions(repo), repo.load(Verify::Now).unwrap());
    let opened = sessions.open_evolution(repo, name, Pupil::default(), &mut store, LIMITS)?;
    Ok(commits(&opened.unwrap()))
}
#[derive(Clone, Copy, PartialEq, Debug)]
enum How {
    /// The log of the session, which brings its checkpoints.
    Saved,
    /// Its entries read again, which have none. So the documents of 0.9.0 say it.
    Read,
    /// That up to each rebase first, in their order, as an earlier recipe did.
    Steps,
}
/// Make everything again that this evolution learned and that lacks.
fn follow(
    repo: &mut Repository,
    name: &str,
    store: &mut Store<'static>,
    how: How,
) -> Evolution<Pupil> {
    let saved = sessions(repo).log(repo, name).unwrap().unwrap();
    let mut made = |log: &Log| {
        let made = log.evolution(Pupil::default(), &Bits, store, LIMITS, FREE);
        made.unwrap()
    };
    if how == How::Saved {
        return made(&saved);
    }
    let entries = saved.entries().iter();
    let log = Log::read(entries.map(|e| (e.as_bytes().to_vec(), e.digest()))).unwrap();
    if how == How::Read {
        return made(&log);
    }
    let is_rebase = |entry: &&Entry| entry.kind() == Kind::Rebase;
    for entry in log.entries().iter().filter(is_rebase) {
        made(&log.until(entry.number() - 1).unwrap());
    }
    made(&log)
}
fn digests(repo: &mut Repository, name: &str) -> Vec<Pin> {
    let log = sessions(repo).log(repo, name).unwrap().unwrap();
    log.entries().iter().map(|entry| entry.digest()).collect()
}
fn is_lacking(compacted: Result<Pack, Failure>) {
    assert!(
        matches!(compacted, Err(Failure::Graph(Error::Incomplete))),
        "{compacted:?}"
    );
}
#[test]
fn what_an_old_version_left_out_is_made_again_from_the_log() {
    let _alone = alone();
    for how in [How::Saved, How::Read, How::Steps] {
        for is_saved in [false, true] {
            rescue(how, is_saved);
        }
    }
}
/// Either a compaction from the store writes what was made, or a save of each evolution.
fn rescue(how: How, is_saved: bool) {
    let scratch = Scratch::new();
    let right = write(&scratch.0.join("right"));
    let file = scratch.0.join("graph");
    fs::copy(DAMAGED, &file).unwrap();

    // How to recognise it.
    assert!(Repository::check_sessions(&file).is_err());
    let mut repo = Repository::open(&file, Durability::System).unwrap();
    let store = repo.load(Verify::Now).unwrap();
    is_lacking(repo.compact(&store, &[], LIMIT));
    for (name, ..) in ALL {
        let refused = opened(&mut repo, name).unwrap_err();
        assert!(matches!(refused, Unopened::Lacking(_)), "{refused}");
    }

    // On a copy, and with the log of every evolution before the compaction.
    let copy = scratch.0.join("copy");
    let mut repo = repo.backup(&copy).unwrap();
    let mut store = repo.load(Verify::Now).unwrap();
    let logs = ALL.map(|(name, ..)| digests(&mut repo, name));
    for ((name, ..), right) in ALL.iter().zip(&right) {
        is_lacking(repo.compact(&store, &[], LIMIT));
        let mut made = follow(&mut repo, name, &mut store, how);
        assert!(commits(&made) == *right, "{name} {how:?}");
        // The steps took what was lacking for others than the last one.
        if is_saved && how != How::Steps {
            let sessions = sessions(&mut repo);
            sessions.save_evolution(&mut repo, name, &mut made).unwrap();
        }
    }
    if !is_saved || how == How::Steps {
        repo.compact(&store, &[], LIMIT).unwrap();
    }
    assert!(logs == ALL.map(|(name, ..)| digests(&mut repo, name)));

    Repository::check_sessions(&copy).unwrap();
    assert!(Repository::check_file(&copy).unwrap().is_empty());
    for ((name, ..), right) in ALL.iter().zip(&right) {
        assert!(opened(&mut repo, name).unwrap() == *right, "{name}");
    }
    // Each goes on, also from its first tick.
    let sessions = sessions(&mut repo);
    for (name, ..) in ALL {
        let mut store = repo.load(Verify::Now).unwrap();
        let ops = Pupil::default();
        let opened = sessions
            .clone()
            .open_evolution(&repo, name, ops, &mut store, LIMITS);
        let mut evolution = opened.unwrap().unwrap();
        evolution
            .intervene(&mut store, 0, PROMPT, Some(0.625))
            .unwrap();
        sessions
            .save_evolution(&mut repo, name, &mut evolution)
            .unwrap();
        let store = repo.load(Verify::Now).unwrap();
        repo.compact(&store, &[], LIMIT).unwrap();
    }
    Repository::check_sessions(&copy).unwrap();
}
/// A store from before a save lacks what that wrote, although the file is whole. Nobody is
/// sent to a rescue then, and loading the store again is enough.
#[test]
fn a_store_from_before_the_save_has_to_be_loaded_again() {
    let _alone = alone();
    let scratch = Scratch::new();
    let file = scratch.0.join("graph");
    let mut repo = Repository::create(&file, Durability::System).unwrap();
    let first = commit(&Store::new(), &[], &base(0.0)).unwrap();
    repo.publish("base", &first, &[]).unwrap();
    let mut old = repo.load(Verify::Now).unwrap();
    let mut store = repo.load(Verify::Now).unwrap();
    let graph = Graph::open(&store, first.pin()).unwrap();
    let mut evolution = Evolution::new(Pupil::default(), &graph, LIMITS).unwrap();
    for value in VALUES {
        let values = [(PROMPT, value), (WAITS, 1.0)];
        evolution.observe(&mut store, values).unwrap();
    }
    let newest = evolution.session().revision();
    evolution.rebase(&mut store, newest).unwrap();
    evolution.settle(&store).unwrap();
    let sessions = sessions(&mut repo);
    sessions
        .save_evolution(&mut repo, "main", &mut evolution)
        .unwrap();
    let refused = sessions.open_evolution(&repo, "main", Pupil::default(), &mut old, LIMITS);
    let refused = refused.map(|_| ()).unwrap_err();
    let refusal = match &refused {
        Unopened::Refused(refusal) | Unopened::Unmade(Unmade::Refused { refusal, .. }) => refusal,
        _ => panic!("{refused:?}"),
    };
    let is_missing = matches!(refusal, Refusal::Graph(Error::Missing | Error::Incomplete));
    assert!(is_missing, "{refused:?}");
    assert_eq!(opened(&mut repo, "main").unwrap(), commits(&evolution));
    Repository::check_sessions(&file).unwrap();
}
/// One budget holds for all of a call: for every base that lacks something, and for following
/// the log behind them.
#[test]
fn a_rescue_keeps_to_one_budget() {
    let _alone = alone();
    let scratch = Scratch::new();
    let file = scratch.0.join("graph");
    fs::copy(DAMAGED, &file).unwrap();
    let mut repo = Repository::open(&file, Durability::System).unwrap();
    let log = sessions(&mut repo).log(&repo, "rounds").unwrap().unwrap();
    // Whether it was enough, and what it ran.
    let run = |most: u64| {
        let mut store = repo.load(Verify::Now).unwrap();
        let mut budget = FREE;
        budget.physical.operations = most;
        let ops = Pupil::default();
        let before = RUNS.load(Relaxed);
        let made = log.evolution(ops, &Bits, &mut store, LIMITS, budget);
        let ran = RUNS.load(Relaxed) - before;
        assert!(ran <= most, "{ran} of {most}");
        match made {
            Ok(_) => (true, ran),
            Err(Unmade::Refused {
                refusal: Refusal::Budget(Measure::Physical, Resource::Operations),
                ..
            }) => (false, ran),
            Err(why) => panic!("{why:?}"),
        }
    };
    let (is_enough, all) = run(u64::MAX - 1);
    assert!(is_enough);
    assert_eq!(run(all), (true, all));
    for less in [1, all / 4, all / 2, all - 1] {
        assert!(!run(less).0, "{less} of {all}");
    }
}
/// Operations that learn something else make other commits. None of them is taken for what
/// is lacking. A budget that is too small is said to be.
#[test]
fn what_cannot_be_learned_again_is_not_made_up() {
    let _alone = alone();
    let scratch = Scratch::new();
    let file = scratch.0.join("graph");
    fs::copy(DAMAGED, &file).unwrap();
    let mut repo = Repository::open(&file, Durability::System).unwrap();
    let mut store = repo.load(Verify::Now).unwrap();
    let log = sessions(&mut repo)
        .log(&repo, "one round")
        .unwrap()
        .unwrap();
    let ops = Pupil::default();
    ops.drift.store(1, std::sync::atomic::Ordering::Relaxed);
    let made = log.evolution(ops, &Bits, &mut store, LIMITS, FREE);
    // Its base can be read here, so following goes on from there and is refused behind it.
    assert!(matches!(made, Err(Unmade::OtherCommit { .. })), "{made:?}");
    let mut small = FREE;
    small.physical.operations = 1;
    let made = log.evolution(Pupil::default(), &Bits, &mut store, LIMITS, small);
    let is_named = matches!(
        &made,
        Err(Unmade::Refused {
            refusal: Refusal::Budget(..),
            ..
        })
    );
    assert!(is_named, "{made:?}");
    let compacted = repo.compact(&store, &[], LIMIT);
    is_lacking(compacted);
}
