#![cfg(all(feature = "compute", feature = "sqlite"))]
//! An evolution has evidence for occurrences that only wrong graphs had. Learning again
//! cannot complete, and a corrected evolution begins from the rest under another name.
#[path = "saved/free.rs"]
#[allow(dead_code)]
mod free;
#[allow(dead_code)]
mod learning;
#[allow(dead_code)]
mod logged;
#[path = "saved/scratch.rs"]
mod scratch;

use free::{free, number, PAGE};
use knotrail::{
    compute::{tables::Failed, *},
    ordered2::*,
    Error, Pin,
};
use learning::{base, Blown, Toy, LIMITS};
use logged::{seen, Bits, Pupil, PROMPT, RUNS, WAITS};
use rusqlite::Connection;
use scratch::Scratch;
use std::{
    collections::BTreeSet,
    fs,
    path::{Path, PathBuf},
    sync::{atomic::Ordering::Relaxed, Arc, Mutex, MutexGuard},
};

const OLD: &str = "main";
const NEW: &str = "corrected";
const OTHER: &str = "other";
const ROOMY: u64 = 1 << 24;
const FREE: Budget = Budget::UNLIMITED;
const VALUES: [f64; 6] = [1.0, 0.5, 0.375, 0.25, 0.75, 1.5];
type Named = (u64, u64, Supply);

/// Calls are counted for the whole process.
fn alone() -> MutexGuard<'static, ()> {
    static ONE: Mutex<()> = Mutex::new(());
    ONE.lock().unwrap_or_else(|e| e.into_inner())
}
fn pupil(drift: u64) -> Pupil {
    let ops = Pupil::default();
    ops.drift.store(drift, Relaxed);
    ops
}
struct Desk {
    scratch: Scratch,
    file: PathBuf,
    repo: Repository,
    store: Store<'static>,
    sessions: Arc<Sessions<Bits>>,
    first: Pin,
    /// Where the wrong one begins, before it is rebased onto the first.
    other: Pin,
}
impl Desk {
    fn new() -> Self {
        let scratch = Scratch::new();
        let file = scratch.0.join("graph");
        let mut repo = Repository::create(&file, Durability::System).unwrap();
        let first = commit(&Store::new(), &[], &base(0.0)).unwrap();
        repo.publish("base", &first, &[]).unwrap();
        let other = commit(&Store::new(), &[], &base(0.5)).unwrap();
        repo.publish("other base", &other, &[]).unwrap();
        Self {
            store: repo.load(Verify::OnRead).unwrap(),
            sessions: Arc::new(Sessions::of(&mut repo, Bits, ROOMY).unwrap()),
            first: first.pin(),
            other: other.pin(),
            file,
            scratch,
            repo,
        }
    }
    /// Go on in a backup of the file.
    fn move_to_backup(&mut self) {
        self.file = self.scratch.0.join("backup");
        self.repo = self.repo.backup(&self.file).unwrap();
        self.sessions = Arc::new(Sessions::of(&mut self.repo, Bits, ROOMY).unwrap());
    }
    fn run(&self, sql: &str) {
        let db = Connection::open(&self.file).unwrap();
        db.execute_batch(sql).unwrap();
    }
    fn begun(&self, drift: u64) -> Evolution<Pupil> {
        let graph = Graph::open(&self.store, self.first).unwrap();
        Evolution::new(pupil(drift), &graph, LIMITS).unwrap()
    }
    /// What every evolution here is told, with corrections that have a place in each.
    fn tell(&mut self, evolution: &mut Evolution<Pupil>, tick: u64, more: &[(u64, f64)]) {
        let values = [(PROMPT, VALUES[tick as usize]), (WAITS, 1.0)];
        let values = values.into_iter().chain(more.iter().copied());
        let store = &mut self.store;
        evolution.observe(store, values).unwrap();
        match tick {
            1 => {
                evolution.intervene(store, 1, PROMPT, Some(0.875)).unwrap();
                evolution.intervene(store, 1, PROMPT, Some(0.625)).unwrap();
            }
            2 => _ = evolution.withdraw(store, 2, WAITS).unwrap(),
            3 => {
                evolution.intervene(store, 3, PROMPT, Some(9.0)).unwrap();
                evolution.intervene(store, 3, PROMPT, None).unwrap();
            }
            4 => {
                evolution.withdraw(store, 4, PROMPT).unwrap();
                evolution.reinstate(store, 4, PROMPT).unwrap();
            }
            _ => {}
        }
    }
    fn right(&mut self) -> Evolution<Pupil> {
        let mut right = self.begun(0);
        (0..VALUES.len() as u64).for_each(|tick| self.tell(&mut right, tick, &[]));
        right.settle(&self.store).unwrap();
        right
    }
    fn save(&mut self, name: &str, evolution: &mut Evolution<Pupil>) -> Result<(), Failed> {
        let sessions = self.sessions.clone();
        sessions.save_evolution(&mut self.repo, name, evolution)
    }
    fn open(&mut self, name: &str) -> Evolution<Pupil> {
        self.store = self.repo.load(Verify::OnRead).unwrap();
        let (sessions, store) = (self.sessions.clone(), &mut self.store);
        let opened = sessions.open_evolution(&self.repo, name, pupil(0), store, LIMITS);
        opened.unwrap().unwrap()
    }
    fn log(&self, name: &str) -> Log {
        self.sessions.log(&self.repo, name).unwrap().unwrap()
    }
    fn digests(&self, name: &str) -> Vec<Pin> {
        let log = self.log(name);
        log.entries().iter().map(|entry| entry.digest()).collect()
    }
    fn origin(&self, name: &str) -> Option<Origin> {
        self.sessions.origin(&self.repo, name).unwrap()
    }
    /// Another evolution is saved and found to be wrong.
    fn refute(&mut self, name: &str) {
        let mut one = self.begun(1);
        one.observe(&mut self.store, [(PROMPT, 1.0)]).unwrap();
        one.settle(&self.store).unwrap();
        self.save(name, &mut one).unwrap();
        let checkpoint = one.checkpoint(&self.store, &Bits).unwrap();
        let sessions = self.sessions.clone();
        sessions
            .save_evolution_checkpoint(&mut self.repo, name, &mut one, &checkpoint)
            .unwrap();
        let log = self.log(name);
        let entry = log.entries().last().unwrap().number();
        let mut store = self.repo.load(Verify::OnRead).unwrap();
        let receipt = log.verify_evolution(entry, pupil(0), &Bits, &mut store, LIMITS, FREE);
        let receipt = receipt.unwrap();
        assert!(receipt.finding.is_some());
        assert_eq!(one.admit(&receipt), Ok(true));
        self.save(name, &mut one).unwrap();
    }
    fn begin(&mut self, without: &[Named]) -> Result<Corrected<Pupil>, Uncorrected<Blown>> {
        let (sessions, without) = (self.sessions.clone(), without.iter().copied());
        let store = &mut self.store;
        let begun = sessions.begin_corrected(&self.repo, OLD, without, pupil(0), store, LIMITS);
        begun.map(Option::unwrap)
    }
}
/// A desk with one that learned wrongly, was told of occurrences that only its graphs have,
/// and is in doubt. With what the right graphs have no place for.
fn stranded() -> (Desk, Vec<Named>) {
    let (mut desk, named) = misled();
    desk.refute(OTHER);
    (desk, named)
}
/// The same before anybody finds out.
fn misled() -> (Desk, Vec<Named>) {
    let mut found = (1..8).filter_map(|drift| {
        let mut desk = Desk::new();
        let right = desk.right();
        let graph = Graph::open(&desk.store, desk.other).unwrap();
        let mut wrong = Evolution::new(pupil(drift), &graph, LIMITS).unwrap();
        let mut named = vec![];
        for tick in 0..VALUES.len() as u64 {
            let there = ids(&desk.store, right.session().revision_at(tick).unwrap());
            let here = ids(&desk.store, wrong.session().revision());
            let only: Vec<u64> = here.difference(&there).copied().collect();
            let more: Vec<_> = only.iter().map(|id| (*id, 0.5 + *id as f64)).collect();
            desk.tell(&mut wrong, tick, &more);
            if tick == 0 {
                wrong.rebase(&mut desk.store, desk.first).unwrap();
            }
            named.extend(only.iter().map(|id| (tick, *id, Supply::Observation)));
            // One is replaced too, and one is withdrawn.
            if let Some(id) = only.first() {
                let store = &mut desk.store;
                wrong.intervene(store, tick, *id, Some(0.5)).unwrap();
                wrong.intervene(store, tick, *id, Some(0.75)).unwrap();
                named.push((tick, *id, Supply::Replacement));
            }
            if let Some(id) = only.last() {
                wrong.withdraw(&mut desk.store, tick, *id).unwrap();
            }
        }
        if named.len() < 4 {
            return None;
        }
        wrong.settle(&desk.store).unwrap();
        desk.save(OLD, &mut wrong).unwrap();
        Some((desk, named))
    });
    found
        .next()
        .expect("no wrong graph has occurrences of its own")
}
fn ids(store: &Store<'_>, pin: Pin) -> BTreeSet<u64> {
    let graph = Graph::open(store, pin).unwrap();
    let has = |node: &u64| graph.occurrence(*node).unwrap().is_some();
    logged::seen_ids().filter(has).collect()
}
fn commits(evolution: &Evolution<Pupil>) -> Vec<Pin> {
    let session = evolution.session();
    let ticks = (0..session.ticks()).map(|tick| session.revision_at(tick).unwrap());
    ticks.chain([session.revision()]).collect()
}
fn names(all: &[Misplaced]) -> Vec<Named> {
    all.iter()
        .map(|one| (one.tick, one.node, one.supply))
        .collect()
}
fn sorted(all: &[Named]) -> Vec<Named> {
    let mut all = all.to_vec();
    all.sort_unstable();
    all
}
/// Learn again until all ticks are done, and return what has no place.
fn learn(desk: &mut Desk, evolution: &mut Evolution<Pupil>) -> Vec<Misplaced> {
    loop {
        let relearned = evolution.learn_again(&mut desk.store).unwrap();
        if relearned.done == relearned.ticks {
            return relearned.misplaced;
        }
    }
}
/// Every one is named with its tick, its occurrence and the reason, and what was supplied
/// can be read from the log. The evolution stays readable and in doubt.
#[test]
fn what_has_no_place_is_reported_exactly() {
    let _alone = alone();
    let (mut desk, expected) = stranded();
    let mut old = desk.open(OLD);
    let before = commits(&old);
    let misplaced = learn(&mut desk, &mut old);
    assert_eq!(sorted(&names(&misplaced)), sorted(&expected));
    let log = desk.log(OLD);
    for one in &misplaced {
        assert_eq!(one.reason, NoPlace::NoOccurrence);
        let said = one.to_string();
        assert!(said.contains(&format!("of {} at tick {}", one.node, one.tick)));
        let (entry, value) = log
            .supplied(one.tick, one.node, one.supply)
            .unwrap()
            .unwrap();
        let right = match one.supply {
            Supply::Replacement => 0.75,
            _ => 0.5 + one.node as f64,
        };
        assert_eq!(Bits.decode(value), Some(right));
        assert_eq!(log.entries()[entry as usize].number(), entry);
    }
    // One that was taken back stands no more, and neither does what nobody supplied.
    let nothing = [
        (3, PROMPT, Supply::Replacement),
        (0, 77, Supply::Observation),
        (99, PROMPT, Supply::Observation),
    ];
    for (tick, node, supply) in nothing {
        assert_eq!(log.supplied(tick, node, supply).unwrap(), None);
    }
    desk.save(OLD, &mut old).unwrap();
    assert!(matches!(old.trust(), Trust::Relearning { .. }));
    let old = desk.open(OLD);
    assert_eq!(old.trust(), Trust::Doubtful);
    assert_eq!(commits(&old), before);
}
/// It learns the graphs of one that never had that evidence, and the first one keeps every
/// entry. That holds after a save, opening, a compaction and a backup.
#[test]
fn a_corrected_evolution_is_one_that_never_had_it() {
    let _alone = alone();
    let (mut desk, named) = stranded();
    let mut right = desk.right();
    let (entries, graphs) = (desk.digests(OLD), commits(&desk.open(OLD)));
    let Corrected {
        mut evolution,
        left_out,
        ..
    } = desk.begin(&named).unwrap();
    assert_eq!(sorted(&names(&left_out)), sorted(&named));
    evolution.settle(&desk.store).unwrap();
    assert_eq!(evolution.trust(), Trust::Unquestioned);
    assert_eq!(seen(evolution.session()), seen(right.session()));
    desk.save(NEW, &mut evolution).unwrap();
    assert_eq!(evolution.trust(), Trust::Unquestioned);
    let check = |desk: &mut Desk, right: &Evolution<Pupil>, at: &str| {
        Repository::check_sessions(&desk.file).unwrap();
        let mut opened = desk.open(NEW);
        assert_eq!(opened.trust(), Trust::Unquestioned, "{at}");
        opened.settle(&desk.store).unwrap();
        assert_eq!(seen(opened.session()), seen(right.session()), "{at}");
        assert_eq!(desk.digests(OLD), entries, "{at}");
        let old = desk.open(OLD);
        assert_eq!(
            (old.trust(), commits(&old)),
            (Trust::Doubtful, graphs.clone()),
            "{at}"
        );
        let origin = desk.origin(NEW).unwrap();
        assert_eq!(origin.name.as_deref(), Some(OLD), "{at}");
        assert_eq!(origin.begin, entries[0], "{at}");
        let last = (entries.len() as u64 - 1, *entries.last().unwrap());
        assert_eq!(origin.last, Some(last), "{at}");
        assert_eq!(origin.left_out.as_ref(), Some(&left_out), "{at}");
        assert_eq!(desk.origin(OLD), None, "{at}");
        opened
    };
    check(&mut desk, &right, "saved");
    // The log alone gives the same, as any other does.
    let mut store = desk.repo.load(Verify::OnRead).unwrap();
    let log = desk.log(NEW);
    let made = log
        .evolution(pupil(0), &Bits, &mut store, LIMITS, FREE)
        .unwrap();
    assert_eq!(commits(&made), commits(&right));
    desk.store = desk.repo.load(Verify::Now).unwrap();
    desk.repo.compact(&desk.store, &[], 1 << 20).unwrap();
    check(&mut desk, &right, "compacted");
    desk.move_to_backup();
    let mut opened = check(&mut desk, &right, "a backup");
    // It goes on, and another process that saves it carries the origin on.
    for evolution in [&mut opened, &mut right] {
        evolution
            .observe(&mut desk.store, [(PROMPT, 0.25)])
            .unwrap();
        evolution.settle(&desk.store).unwrap();
    }
    desk.save(NEW, &mut opened).unwrap();
    check(&mut desk, &right, "one more tick");
}
/// Nothing goes without being named, and nothing goes that has a place. A refusal says all of
/// it at once and writes nothing.
#[test]
fn what_is_named_has_to_be_what_has_no_place() {
    let _alone = alone();
    let (mut desk, named) = stranded();
    let file = |desk: &Desk| (desk.digests(OLD), desk.repo.branches().unwrap());
    let before = file(&desk);
    let mut refused = |without: &[Named]| match desk.begin(without) {
        Err(Uncorrected::Misnamed { unnamed, needless }) => (names(&unnamed), needless),
        other => panic!("{other:?}"),
    };
    let (unnamed, needless) = refused(&[]);
    assert_eq!((sorted(&unnamed), needless), (sorted(&named), vec![]));
    let (unnamed, needless) = refused(&named[1..]);
    assert_eq!((unnamed, needless), (vec![named[0]], vec![]));
    // One has a place, one was taken back, and two were never supplied.
    let odd = [
        (0, PROMPT, Supply::Observation),
        (3, PROMPT, Supply::Replacement),
        (4, 77, Supply::Observation),
        (99, PROMPT, Supply::Observation),
    ];
    let (unnamed, needless) = refused(&[&named[..], &odd].concat());
    assert_eq!((unnamed, needless), (vec![], odd.to_vec()));
    let (unnamed, needless) = refused(&odd[..1]);
    assert_eq!(
        (sorted(&unnamed), needless),
        (sorted(&named), odd[..1].to_vec())
    );
    let said = desk.begin(&odd[..1]).unwrap_err().to_string();
    assert!(
        said.contains("tick 0") && said.contains(&named[0].1.to_string()),
        "{said}"
    );
    assert_eq!(file(&desk), before);
    let sessions = desk.sessions.clone();
    assert_eq!(sessions.look(&desk.repo, NEW).unwrap(), None);
    // Nor for one that is not in doubt, or not there.
    let mut told = desk.begun(0);
    sessions.begin_evolution(&desk.repo, &mut told).unwrap();
    desk.tell(&mut told, 0, &[]);
    desk.save("sound", &mut told).unwrap();
    let store = &mut desk.store;
    let made = sessions.begin_corrected(&desk.repo, "sound", [], pupil(0), store, LIMITS);
    let unsupported = Refusal::Graph(Error::Unsupported);
    assert!(
        matches!(&made, Err(Uncorrected::Unopened(Unopened::Refused(why))) if *why == unsupported),
        "{made:?}"
    );
    let made = sessions.begin_corrected(&desk.repo, "nobody", [], pupil(0), store, LIMITS);
    assert!(made.unwrap().is_none());
}
/// It takes no shared result: it runs the same whether or not somebody saved all that it needs.
#[test]
fn nothing_is_taken_from_what_was_saved() {
    let _alone = alone();
    let (mut desk, named) = stranded();
    let mut runs = vec![];
    for name in [NEW, "again"] {
        let before = RUNS.load(Relaxed);
        let mut one = desk.begin(&named).unwrap().evolution;
        one.settle(&desk.store).unwrap();
        runs.push(RUNS.load(Relaxed) - before);
        desk.save(name, &mut one).unwrap();
        // The first one is shared from here on.
        assert!(desk.sessions.held(&desk.repo).unwrap() > 0);
    }
    assert!(runs[0] > VALUES.len() as u64);
    assert_eq!(runs[0], runs[1]);
}
/// A result is found to be wrong before the first save. That is saved and in doubt, and says
/// where it comes from all the same. Learning again carries that on.
#[test]
fn a_refutation_before_the_first_save_keeps_the_origin() {
    let _alone = alone();
    let (mut desk, named) = stranded();
    let right = desk.right();
    let mut one = desk.begin(&named).unwrap().evolution;
    desk.refute("third");
    desk.save(NEW, &mut one).unwrap();
    let origin = desk.origin(NEW).unwrap();
    assert_eq!(names(origin.left_out.as_ref().unwrap()).len(), named.len());
    let trust = |desk: &mut Desk| desk.open(NEW).trust();
    assert_eq!(
        (one.trust(), trust(&mut desk)),
        (Trust::Doubtful, Trust::Doubtful)
    );
    // Nor if the list of refutations is made again.
    desk.run("DELETE FROM knotrail_doubt WHERE owner=x''");
    assert_eq!(trust(&mut desk), Trust::Doubtful);
    desk.save(NEW, &mut one).unwrap();
    assert_eq!(trust(&mut desk), Trust::Doubtful);
    assert_eq!(desk.origin(NEW).as_ref(), Some(&origin));
    // Another process does it, which knows the origin only from the row.
    drop(one);
    let mut opened = desk.open(NEW);
    assert_eq!(learn(&mut desk, &mut opened), vec![]);
    desk.save(NEW, &mut opened).unwrap();
    assert_eq!(trust(&mut desk), Trust::Unquestioned);
    assert_eq!(commits(&opened), commits(&right));
    assert_eq!(desk.origin(NEW), Some(origin));
}
/// A row that only names an origin says nothing about trust, neither for nor against it. It
/// counts for nobody where nothing is refuted, and if it is damaged nobody knows what it was.
#[test]
fn a_row_that_only_names_an_origin_gives_no_trust() {
    let _alone = alone();
    let (mut desk, named) = stranded();
    let mut one = desk.begin(&named).unwrap().evolution;
    desk.refute("third");
    desk.save(NEW, &mut one).unwrap();
    let db = Connection::open(&desk.file).unwrap();
    let begin = desk.digests(NEW)[0];
    let find = "SELECT content FROM knotrail_doubt WHERE owner=?1";
    let content: Vec<u8> = db.query_row(find, [begin], |r| r.get(0)).unwrap();
    // In a repository without a refutation, under the first entry of its session.
    let mut clean = Desk::new();
    let mut right = clean.right();
    clean.save(NEW, &mut right).unwrap();
    assert_eq!(clean.open(NEW).trust(), Trust::Unquestioned);
    clean.run("DELETE FROM knotrail_doubt");
    let owner = clean.digests(NEW)[0];
    let digest = knotrail::pin(
        &[
            b"knotrail.doubt.3",
            &32u64.to_le_bytes()[..],
            &owner,
            &content,
        ]
        .concat(),
    );
    let db = Connection::open(&clean.file).unwrap();
    let add = "INSERT INTO knotrail_doubt VALUES(?1,?2,?3)";
    db.execute(add, (owner, &content, digest)).unwrap();
    assert_eq!(clean.open(NEW).trust(), Trust::Unquestioned);
    clean.run("UPDATE knotrail_doubt SET digest=zeroblob(32)");
    assert_eq!(clean.open(NEW).trust(), Trust::Doubtful);
    let restore = "UPDATE knotrail_doubt SET digest=?1";
    db.execute(restore, [digest]).unwrap();
    // As soon as the log of anybody has a refutation, it gives no trust.
    clean.refute(OTHER);
    clean.run("DELETE FROM knotrail_doubt WHERE owner=x''");
    assert_eq!(clean.open(NEW).trust(), Trust::Doubtful);
    // What it says of an origin belongs to another session.
    let said = clean.sessions.origin(&clean.repo, NEW);
    assert!(
        matches!(said, Err(Failed::Store(Failure::Graph(Error::Damaged)))),
        "{said:?}"
    );
}
/// The row can be lost or damaged. Then the branch still says where it comes from, and
/// nobody takes what was left out for nothing.
#[test]
fn a_lost_row_leaves_the_branch() {
    let _alone = alone();
    let (mut desk, named) = stranded();
    let mut one = desk.begin(&named).unwrap().evolution;
    desk.save(NEW, &mut one).unwrap();
    drop(one);
    let whole = desk.origin(NEW).unwrap();
    // It has a digest of its own.
    desk.run("UPDATE knotrail_doubt SET digest=zeroblob(32) WHERE owner<>x''");
    assert_eq!(desk.origin(NEW).as_ref(), Some(&whole));
    assert_eq!(desk.open(NEW).trust(), Trust::Doubtful);
    let mut opened = desk.open(NEW);
    learn(&mut desk, &mut opened);
    let refused = desk.save(NEW, &mut opened);
    assert!(matches!(refused, Err(Failed::Suspect)), "{refused:?}");
    let sessions = desk.sessions.clone();
    sessions.forget_results(&mut desk.repo).unwrap();
    desk.save(NEW, &mut opened).unwrap();
    assert_eq!(
        desk.origin(NEW).as_ref(),
        Some(&whole),
        "carried on from a damaged row"
    );
    desk.run("UPDATE knotrail_doubt SET content=x'00' WHERE owner<>x''");
    let mut of_branch = whole;
    (of_branch.last, of_branch.left_out) = (None, None);
    assert_eq!(desk.origin(NEW).as_ref(), Some(&of_branch));
    let begin = desk.repo.branches().unwrap();
    let is_ours = |(name, _): &&(String, Pin)| name.starts_with("knotrail/corrected/");
    let ours: Vec<_> = begin.iter().filter(is_ours).collect();
    assert_eq!(ours.len(), 1);
    assert_eq!(ours[0].1, desk.first);
    desk.run("DROP TABLE knotrail_doubt");
    assert_eq!(desk.origin(NEW), Some(of_branch));
    let missing = desk.sessions.origin(&desk.repo, "nobody");
    assert!(
        matches!(missing, Err(Failed::Store(Failure::Graph(Error::Missing)))),
        "{missing:?}"
    );
}
/// The old name is taken, and so can be that of the branch. Nothing is written then.
#[test]
fn a_taken_name_is_refused_and_overwrites_nothing() {
    let _alone = alone();
    let (mut desk, named) = stranded();
    let copy = desk.scratch.0.join("copy");
    let mut twin = desk.repo.backup(&copy).unwrap();
    let mut one = desk.begin(&named).unwrap().evolution;
    let before = (desk.digests(OLD), desk.repo.branches().unwrap());
    let is_stale = |saved: Result<(), Failed>| {
        let is = matches!(saved, Err(Failed::Store(Failure::Graph(Error::Stale))));
        assert!(is, "{saved:?}");
    };
    is_stale(desk.save(OLD, &mut one));
    assert_eq!((desk.digests(OLD), desk.repo.branches().unwrap()), before);
    desk.save(NEW, &mut one).unwrap();
    let is_ours = |name: &String| name.starts_with("knotrail/corrected/");
    let mut heads = desk
        .repo
        .branches()
        .unwrap()
        .into_iter()
        .map(|(name, _)| name);
    let branch = heads.find(is_ours).unwrap();
    // The same in a copy, where somebody has a branch of that name.
    twin.branch(&branch, "base").unwrap();
    desk.repo = twin;
    desk.sessions = Arc::new(Sessions::of(&mut desk.repo, Bits, ROOMY).unwrap());
    desk.store = desk.repo.load(Verify::OnRead).unwrap();
    let mut one = desk.begin(&named).unwrap().evolution;
    let before = desk.repo.branches().unwrap();
    is_stale(desk.save(NEW, &mut one));
    assert_eq!(desk.repo.branches().unwrap(), before);
    assert_eq!(desk.sessions.look(&desk.repo, NEW).unwrap(), None);
    desk.save("another", &mut one).unwrap();
    assert_eq!(desk.origin("another").unwrap().name.as_deref(), Some(OLD));
}
/// The old one goes on being doubtful when somebody saves it, and says so. An error on the
/// way leaves nothing behind.
#[test]
fn a_call_that_is_stopped_leaves_nothing() {
    let _alone = alone();
    let (mut desk, named) = stranded();
    let sessions = desk.sessions.clone();
    let before = (desk.digests(OLD), desk.repo.branches().unwrap());
    let options = Options {
        budget: Budget {
            stop: Some(Arc::new(|| true)),
            ..FREE
        },
        ..LIMITS
    };
    let without = named.iter().copied();
    let store = &mut desk.store;
    let made = sessions.begin_corrected(&desk.repo, OLD, without, pupil(0), store, options);
    assert!(matches!(made, Err(Uncorrected::Unopened(_))));
    assert_eq!((desk.digests(OLD), desk.repo.branches().unwrap()), before);
    let mut one = desk.begin(&named).unwrap().evolution;
    desk.save(NEW, &mut one).unwrap();
}
/// SQLite cannot read a page of the table. A recovery makes it again from the logs, which do
/// not say where a session comes from. So it carries over what can still be read, and the
/// branch says the rest.
#[test]
fn a_recovery_keeps_the_origin_that_it_can_read() {
    let _alone = alone();
    // Where in the page: its kind, or where its first row is, that of the repository.
    for (at, is_read) in [(0, false), (8, true)] {
        let (mut desk, named) = stranded();
        let mut one = desk.begin(&named).unwrap().evolution;
        desk.save(NEW, &mut one).unwrap();
        drop(one);
        let mut expected = desk.origin(NEW).unwrap();
        let entries = (desk.digests(OLD), desk.digests(NEW));
        let db = Connection::open(&desk.file).unwrap();
        let ask = |sql: &str| db.query_row(sql, [], |r| r.get::<_, i64>(0)).unwrap();
        let page = ask("SELECT rootpage FROM sqlite_schema WHERE name='knotrail_doubt'");
        let start = ((page - 1) * ask("PRAGMA page_size")) as usize + at;
        assert_eq!(ask("PRAGMA wal_checkpoint(TRUNCATE)"), 0);
        drop(db);
        let mut bytes = std::fs::read(&desk.file).unwrap();
        bytes[start..start + 2].iter_mut().for_each(|b| *b ^= 0x7f);
        std::fs::write(&desk.file, bytes).unwrap();

        let to = desk.scratch.0.join("recovered");
        let (repo, recovered) = Repository::recover(&desk.file, &to).unwrap();
        assert!(recovered.doubt_again, "{at}");
        (desk.repo, desk.file) = (repo, to);
        desk.sessions = Arc::new(Sessions::of(&mut desk.repo, Bits, ROOMY).unwrap());
        assert_eq!(Repository::check_file(&desk.file).unwrap(), [""; 0]);
        if !is_read {
            (expected.last, expected.left_out) = (None, None);
        }
        assert_eq!(desk.origin(NEW).as_ref(), Some(&expected), "{at}");
        assert_eq!((desk.digests(OLD), desk.digests(NEW)), entries, "{at}");
        // It carries over no trust, and the refutation is known.
        for name in [OLD, NEW] {
            assert_eq!(desk.open(name).trust(), Trust::Doubtful, "{at}");
        }
        let mut opened = desk.open(NEW);
        assert_eq!(learn(&mut desk, &mut opened), vec![]);
        desk.save(NEW, &mut opened).unwrap();
        assert_eq!(desk.open(NEW).trust(), Trust::Unquestioned, "{at}");
        assert_eq!(desk.origin(NEW), Some(expected), "{at}");
    }
}
/// The prompt removes an occurrence that is not there if its value is 2. It can drift.
struct Picky {
    toy: Toy,
    drift: f64,
}
impl Operations for Picky {
    type Value = f64;
    type Error = Blown;
    fn version(&self) -> Pin {
        [6; 32]
    }
    fn run(&self, call: Call<'_, f64>) -> Result<f64, Blown> {
        let drift = if call.node.id == PROMPT {
            self.drift
        } else {
            0.0
        };
        Ok(self.toy.run(call)? + drift)
    }
    fn identity(&self, value: &f64) -> Pin {
        self.toy.identity(value)
    }
    fn delay(&self, edge: &Outgoing<'_>) -> u64 {
        self.toy.delay(edge)
    }
}
impl Evolve for Picky {
    fn is_editor(&self, node: &Occurrence<'_>) -> bool {
        node.id == PROMPT
    }
    fn edits(&self, _: &Occurrence<'_>, value: &f64) -> Vec<Edit> {
        let is_refused = *value == 2.0;
        is_refused
            .then_some(Edit::RemoveNode(999))
            .into_iter()
            .collect()
    }
}
/// A correction would have prevented the edit, and it follows after the observation. So the
/// call is refused with what the graph said, and nothing is written.
#[test]
fn an_edit_that_is_refused_on_the_way_begins_nothing() {
    let _alone = alone();
    let picky = |drift| Picky {
        toy: Toy::default(),
        drift,
    };
    let mut desk = Desk::new();
    let graph = Graph::open(&desk.store, desk.first).unwrap();
    let mut old = Evolution::new(picky(1.0), &graph, LIMITS).unwrap();
    old.observe(&mut desk.store, [(PROMPT, 2.0)]).unwrap();
    old.intervene(&mut desk.store, 0, PROMPT, Some(1.0))
        .unwrap();
    old.settle(&desk.store).unwrap();
    let sessions = desk.sessions.clone();
    sessions
        .save_evolution(&mut desk.repo, OLD, &mut old)
        .unwrap();
    desk.refute(OTHER);
    let before = (desk.digests(OLD), desk.repo.branches().unwrap());
    let store = &mut desk.store;
    let made = sessions.begin_corrected(&desk.repo, OLD, [], picky(0.0), store, LIMITS);
    let why = match made {
        Err(Uncorrected::Unopened(Unopened::Refused(why))) => why,
        Err(other) => panic!("{other:?}"),
        Ok(_) => panic!("an edit that does not fit was taken"),
    };
    assert_eq!(why, Refusal::Graph(Error::Missing));
    assert_eq!((desk.digests(OLD), desk.repo.branches().unwrap()), before);
    // The first one does not need it: learning again there knows the correction before.
    let store = &mut desk.store;
    let opened = sessions.open_evolution(&desk.repo, OLD, picky(0.0), store, LIMITS);
    let mut opened = opened.unwrap().unwrap();
    let relearned = opened.learn_again(store).unwrap();
    assert_eq!((relearned.done, relearned.misplaced), (1, vec![]));
}
/// One that began where a result was refuted is saved in a copy from before that. Nothing is
/// refuted there, and a lost row does not make it so.
#[test]
fn a_lost_list_refutes_nothing_in_a_copy_from_before() {
    let _alone = alone();
    let (mut desk, named) = misled();
    let copy = desk.scratch.0.join("copy");
    let before = desk.repo.backup(&copy).unwrap();
    desk.refute(OTHER);
    let mut one = desk.begin(&named).unwrap().evolution;
    (desk.repo, desk.file) = (before, copy);
    desk.sessions = Arc::new(Sessions::of(&mut desk.repo, Bits, ROOMY).unwrap());
    desk.save(NEW, &mut one).unwrap();
    drop(one);
    let origin = desk.origin(NEW);
    assert!(origin.is_some());
    let check = |desk: &mut Desk, trust: Trust| {
        for name in [OLD, NEW] {
            assert_eq!(desk.open(name).trust(), trust, "{name}");
        }
        assert_eq!(desk.origin(NEW), origin);
    };
    check(&mut desk, Trust::Unquestioned);
    desk.run("DELETE FROM knotrail_doubt WHERE owner=x''");
    check(&mut desk, Trust::Unquestioned);
    let mut opened = desk.open(NEW);
    opened.observe(&mut desk.store, [(PROMPT, 0.25)]).unwrap();
    desk.save(NEW, &mut opened).unwrap();
    check(&mut desk, Trust::Unquestioned);
    // A refutation here counts, also without the list, and learning again ends the doubt.
    desk.refute("third");
    desk.run("DELETE FROM knotrail_doubt WHERE owner=x''");
    check(&mut desk, Trust::Doubtful);
    let mut opened = desk.open(NEW);
    assert_eq!(learn(&mut desk, &mut opened), vec![]);
    desk.save(NEW, &mut opened).unwrap();
    assert_eq!(desk.open(NEW).trust(), Trust::Unquestioned);
    assert_eq!(desk.origin(NEW), origin);
}
/// It is told what `begin_evolution` tells: what is known of its base, or that the file does
/// not say any more what was found to be wrong.
#[test]
fn it_begins_only_where_the_refutations_are_known() {
    let _alone = alone();
    let (mut desk, named) = stranded();
    let one = desk.begin(&named).unwrap().evolution;
    let mut other = desk.begun(0);
    desk.sessions
        .begin_evolution(&desk.repo, &mut other)
        .unwrap();
    // What was given up before the first save is no damage, so nothing speaks against the base.
    // Whoever is not saved yet does not hear of what others find, and says that nobody asked.
    for new in [&one, &other] {
        let asked = desk.sessions.base_trust(&desk.repo, new.session(), 100);
        assert_eq!(asked.unwrap(), BaseTrust::NoKnownIssue);
        assert_eq!(new.session().base_trust(), BaseTrust::default());
    }
    drop((one, other));
    // The log of somebody whom nobody doubts cannot be read, so it can have learned the base.
    // Both write down what they found, although neither is saved.
    let mut third = desk.right();
    desk.save("third", &mut third).unwrap();
    desk.run(
        "UPDATE knotrail_log SET digest=zeroblob(32) WHERE number=1 AND
         session=(SELECT id FROM knotrail_session WHERE name='third')",
    );
    let one = desk.begin(&named).unwrap().evolution;
    let mut other = desk.begun(0);
    let sessions = desk.sessions.clone();
    sessions.begin_evolution(&desk.repo, &mut other).unwrap();
    for new in [&one, &other] {
        let unread = BaseTrust::NotKnown(Unsure::Unread);
        assert_eq!(new.session().base_trust(), unread);
    }
    drop((one, other));
    // A row of a session says that there was one, and no list and no log says which.
    let (mut desk, named) = misled();
    desk.run(
        "DELETE FROM knotrail_doubt;
         INSERT INTO knotrail_doubt VALUES(randomblob(32),x'00',zeroblob(32))",
    );
    let before = desk.repo.branches().unwrap();
    let refused = desk.begin(&named).unwrap_err();
    assert!(
        matches!(
            &refused,
            Uncorrected::Unopened(Unopened::Saved(Failed::Refuted))
        ),
        "{refused:?}"
    );
    assert_eq!(desk.repo.branches().unwrap(), before);
}
const WARM: &str = "warm";
/// What nobody can compute again, without what the warm one adds. Saves join the pages of
/// the graphs, so [`graphs`] looks at those.
const KEPT: [&str; 6] = [
    "knotrail_head WHERE branch<>'warm'",
    "knotrail_note",
    "knotrail_session WHERE name<>'warm'",
    "knotrail_log WHERE session NOT IN (SELECT id FROM knotrail_session WHERE name='warm')",
    "knotrail_tick WHERE session NOT IN (SELECT id FROM knotrail_session WHERE name='warm')",
    "knotrail_checkpoint",
];
fn evidence(file: &Path) -> BTreeSet<String> {
    let db = Connection::open(file).unwrap();
    let mut all = BTreeSet::new();
    for table in KEPT {
        let mut find = db.prepare(&format!("SELECT * FROM {table}")).unwrap();
        let columns = find.column_count();
        let mut rows = find.query([]).unwrap();
        // It ends where the file cannot be read.
        while let Ok(Some(r)) = rows.next() {
            let row: Vec<String> = (0..columns)
                .map(|i| format!("{:?}", r.get_ref(i)))
                .collect();
            all.insert(format!("{table} {row:?}"));
        }
    }
    all
}
/// Whether all graphs that branches name can be read from the file.
fn graphs(file: &Path, of: &[(String, Pin)]) -> bool {
    let repo = Repository::open(file, Durability::System).unwrap();
    let Ok(store) = repo.load(Verify::Now) else {
        return false;
    };
    of.iter().all(|(_, tip)| Graph::open(&store, *tip).is_ok())
}
fn used(file: &Path, of: &str) -> BTreeSet<usize> {
    let db = Connection::open(file).unwrap();
    let find = format!("SELECT pageno FROM dbstat WHERE {of}");
    let mut find = db.prepare(&find).unwrap();
    let rows = find.query_map([], |r| r.get::<_, i64>(0)).unwrap();
    rows.map(|page| page.unwrap() as usize).collect()
}
/// Open the file, save another one until the pages are known, and then save a corrected one
/// for the first time. Returns what was refused of that, or None if it did not come to that.
fn save_corrected(
    desk: &mut Desk,
    bytes: &[u8],
    named: Option<&[Named]>,
) -> Option<Result<(), Failed>> {
    for beside in ["-wal", "-shm"] {
        _ = fs::remove_file(format!("{}{beside}", desk.file.display()));
    }
    fs::write(&desk.file, bytes).unwrap();
    desk.repo = Repository::open(&desk.file, Durability::System).unwrap();
    desk.sessions = Arc::new(Sessions::of(&mut desk.repo, Bits, ROOMY).unwrap());
    let mut warm = desk.open(WARM);
    for n in 0..2 {
        let told = [(PROMPT, f64::from(n) + 0.125), (WAITS, 1.0)];
        warm.observe(&mut desk.store, told).unwrap();
        desk.save(WARM, &mut warm).ok()?;
    }
    let mut one = desk.begin(named?).unwrap().evolution;
    // So much that its log takes pages of its own.
    for n in 0..60 {
        let told = [(PROMPT, f64::from(n) / 7.0), (WAITS, 1.0)];
        one.observe(&mut desk.store, told).unwrap();
    }
    let done = desk.save(NEW, &mut one);
    if done.is_err() {
        // Nor does the next one go through, on other pages.
        assert!(desk.save(NEW, &mut one).is_err(), "{done:?}");
    }
    Some(done)
}
/// Close the file, so that all of it is in one place.
fn close(desk: &mut Desk) {
    desk.sessions = Desk::new().sessions;
    desk.store = Store::new();
    desk.repo = Repository::create(&desk.scratch.0.join("nothing"), Durability::System)
        .unwrap_or_else(|_| {
            Repository::open(&desk.scratch.0.join("nothing"), Durability::System).unwrap()
        });
}
/// The list of free pages names a page in use, and the first save of a corrected evolution
/// takes it for its log, its branch, its graphs or what says where it comes from.
#[test]
fn the_first_save_of_a_corrected_one_writes_over_nothing() {
    let _alone = alone();
    let (mut desk, named) = stranded();
    let mut warm = desk.begun(0);
    desk.sessions
        .begin_evolution(&desk.repo, &mut warm)
        .unwrap();
    warm.observe(&mut desk.store, [(PROMPT, 3.0), (WAITS, 1.0)])
        .unwrap();
    desk.save(WARM, &mut warm).unwrap();
    // It holds a connection that reads. Nobody may have the file open when it is replaced.
    drop(warm);
    // Then there are free pages.
    let note = Note {
        kind: "much".into(),
        data: vec![7; 200_000],
    };
    let more = commit(&Store::new(), &[], &base(0.75)).unwrap();
    desk.repo.publish("more", &more, &[note]).unwrap();
    desk.run("DELETE FROM knotrail_note WHERE kind='much'");
    let mut heads = desk.repo.branches().unwrap();
    heads.retain(|(name, _)| name != WARM);
    close(&mut desk);
    let (healthy, file) = (fs::read(&desk.file).unwrap(), desk.file.clone());
    let was = evidence(&file);
    // Which free pages the corrected one takes. What the first save after an opening writes
    // over is not noticed for every table.
    assert!(save_corrected(&mut desk, &healthy, None).is_none());
    close(&mut desk);
    let before = fs::read(&file).unwrap();
    assert!(save_corrected(&mut desk, &healthy, Some(&named))
        .unwrap()
        .is_ok());
    close(&mut desk);
    let is = evidence(&file);
    let lost: Vec<_> = was.difference(&is).collect();
    assert!(lost.is_empty() && graphs(&file, &heads), "{lost:?}");
    let after = fs::read(&file).unwrap();
    // The bytes of a page. A shorter file does not have it.
    let page = |bytes: &[u8], n: usize| bytes.get((n - 1) * PAGE..n * PAGE).map(<[u8]>::to_vec);
    let slots: Vec<usize> = free(&healthy)
        .into_iter()
        .filter(|slot| {
            let n = number(&healthy, *slot);
            let is = page(&before, n);
            is == page(&healthy, n) && is != page(&after, n)
        })
        .collect();
    assert!(!slots.is_empty());
    fs::write(&file, &healthy).unwrap();
    let of = "name NOT LIKE 'knotrail_placed%' AND name NOT LIKE 'knotrail_result%'";
    let (mut early, mut late, mut fine) = (0, 0, 0);
    for page in used(&file, of) {
        for slot in slots.iter().step_by(6) {
            let mut bytes = healthy.clone();
            let name = u32::try_from(page).unwrap().to_be_bytes();
            bytes[*slot..*slot + 4].copy_from_slice(&name);
            let done = save_corrected(&mut desk, &bytes, Some(&named));
            close(&mut desk);
            match &done {
                None => early += 1,
                Some(Err(_)) => late += 1,
                Some(Ok(())) => fine += 1,
            }
            let is = evidence(&file);
            let lost: Vec<_> = was.difference(&is).collect();
            assert!(lost.is_empty(), "page {page} at {slot}, {done:?}: {lost:?}");
            assert!(graphs(&file, &heads), "page {page} at {slot}, {done:?}");
        }
    }
    println!("refused before {early}, refused {late}, not met {fine}");
    assert!(late > 20, "{early} {late} {fine}");
}
