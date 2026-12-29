#![cfg(all(feature = "compute", feature = "sqlite"))]
//! What v0.10.1 left behind a refutation is not used here, and may still be all that there is
//! of an operation that is gone. So a save leaves it as v0.10.1 can read it: the results, and
//! the rows that say where they hold. **A row stays only for ticks that nothing new can reach.**
//! One that named an old result for a place that changed would be worse than none.
//!
//! `tests/data/left-0.10.1.db` was made by this file in the released v0.10.1:
//! `FILES=... cargo test --all-features --test left_by_older -- --ignored make`. With the same
//! variable the steps leave their files there, and `--ignored read` reads them in v0.10.1.
#[allow(dead_code)]
mod learning;
#[allow(dead_code)]
mod logged;
#[path = "saved/scratch.rs"]
#[allow(dead_code)]
mod scratch;

use knotrail::{compute::*, ordered2::*};
use learning::{base, LIMITS};
use logged::{seen_ids, Bits, Pupil, PROMPT, WAITS};
use rusqlite::Connection;
use scratch::Scratch;
use std::{
    collections::BTreeMap,
    env, fs,
    path::{Path, PathBuf},
    sync::{atomic::Ordering::Relaxed, Arc},
};

const FREE: Budget = Budget::UNLIMITED;
const FILE: &str = "left-0.10.1.db";
/// An evolution that was told of the refutation before its first tick.
const TOLD: &str = "told";
/// A session that does not learn.
const PLAIN: &str = "plain";
const RIGHT: u64 = 0;
/// Every operation refuses with this, as if it were gone.
const GONE: u64 = u64::MAX;
const VALUES: [f64; 4] = [0.25, 1.0, 0.5, 0.75];
/// The tick that is corrected.
const AT: u64 = 2;

/// The bits of a value by tick and occurrence.
type Values = BTreeMap<(u64, u64), u64>;

fn pupil(drift: u64) -> Pupil {
    let ops = Pupil::default();
    ops.drift.store(drift, Relaxed);
    ops
}
fn first() -> Commit {
    commit(&Store::new(), &[], &base(0.0)).unwrap()
}
fn told(value: f64) -> [(u64, f64); 2] {
    [(PROMPT, value), (WAITS, 1.0)]
}
fn values(session: &Session<Pupil>) -> Values {
    let places = (0..session.ticks()).flat_map(|tick| seen_ids().map(move |id| (tick, id)));
    let value = |(tick, id)| match session.status(tick, id)? {
        Status::Value(value) => Some(((tick, id), value.to_bits())),
        _ => None,
    };
    places.filter_map(value).collect()
}
/// What somebody does with a session or an evolution between opening it and saving it.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Step {
    Nothing,
    Settle,
    Tick,
    Correct,
    /// A tick is saved, and then the correction by the same process.
    Both,
}
use Step::*;
impl Step {
    /// The first tick that it can change.
    fn reaches(self) -> u64 {
        match self {
            Nothing | Settle => u64::MAX,
            Tick => VALUES.len() as u64,
            Correct | Both => AT,
        }
    }
}
enum Runs {
    Evolution(Evolution<Pupil>),
    Session(Session<Pupil>),
}
impl Runs {
    fn new(name: &str, store: &Store<'_>, drift: u64) -> Self {
        let graph = Graph::open(store, first().pin()).unwrap();
        match name {
            TOLD => Self::Evolution(Evolution::new(pupil(drift), &graph, LIMITS).unwrap()),
            _ => Self::Session(Session::new(pupil(drift), &graph, LIMITS).unwrap()),
        }
    }
    fn session(&self) -> &Session<Pupil> {
        match self {
            Self::Evolution(one) => one.session(),
            Self::Session(one) => one,
        }
    }
    fn observe(&mut self, store: &mut Store<'_>, value: f64) {
        match self {
            Self::Evolution(one) => _ = one.observe(store, told(value)).unwrap(),
            Self::Session(one) => {
                let graph = Graph::open(store, first().pin()).unwrap();
                one.observe(&graph, told(value)).unwrap();
            }
        }
    }
    fn correct(&mut self, store: &mut Store<'_>) {
        match self {
            Self::Evolution(one) => _ = one.withdraw(store, AT, PROMPT).unwrap(),
            Self::Session(one) => {
                let graph = Graph::open(store, first().pin()).unwrap();
                one.withdraw(&graph, AT, PROMPT).unwrap();
            }
        }
    }
    fn settle(&mut self, store: &Store<'_>) {
        match self {
            Self::Evolution(one) => _ = one.settle(store).unwrap(),
            Self::Session(one) => {
                let graph = Graph::open(store, first().pin()).unwrap();
                one.settle(&graph).unwrap();
            }
        }
    }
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
        let sessions = Arc::new(Sessions::of(&mut repo, Bits, 1 << 24).unwrap());
        Self {
            file: file.into(),
            store: repo.load(Verify::OnRead).unwrap(),
            repo,
            sessions,
        }
    }
    fn save(&mut self, name: &str, runs: &mut Runs) {
        let repo = &mut self.repo;
        match runs {
            Runs::Evolution(one) => self.sessions.save_evolution(repo, name, one).unwrap(),
            Runs::Session(one) => self.sessions.save(repo, name, one).unwrap(),
        }
    }
    fn saved(&mut self, name: &str, drift: u64, options: Options) -> Runs {
        let (sessions, repo, store) = (&self.sessions, &self.repo, &mut self.store);
        let ops = pupil(drift);
        match name {
            TOLD => {
                let opened = sessions.open_evolution(repo, name, ops, store, options);
                Runs::Evolution(opened.unwrap().unwrap())
            }
            _ => {
                let opened = sessions.open(repo, name, ops, store, options);
                Runs::Session(opened.unwrap().unwrap())
            }
        }
    }
    /// A result is found to be wrong, and both are begun after it.
    fn left(file: &Path) {
        let mut repo = Repository::create(file, Durability::System).unwrap();
        repo.publish("base", &first(), &[]).unwrap();
        drop(repo);
        let mut desk = Self::open(file);
        let sessions = desk.sessions.clone();
        let graph = Graph::open(&desk.store, first().pin()).unwrap();
        let mut one = Evolution::new(pupil(1), &graph, LIMITS).unwrap();
        one.observe(&mut desk.store, told(2.0)).unwrap();
        one.settle(&desk.store).unwrap();
        let name = "refuted";
        sessions
            .save_evolution(&mut desk.repo, name, &mut one)
            .unwrap();
        let checkpoint = one.checkpoint(&desk.store, &Bits).unwrap();
        sessions
            .save_evolution_checkpoint(&mut desk.repo, name, &mut one, &checkpoint)
            .unwrap();
        let log = sessions.log(&desk.repo, name).unwrap().unwrap();
        let entry = log.entries().last().unwrap().number();
        let store = &mut desk.store;
        let receipt = log.verify_evolution(entry, pupil(RIGHT), &Bits, store, LIMITS, FREE);
        one.admit(&receipt.unwrap()).unwrap();
        sessions
            .save_evolution(&mut desk.repo, name, &mut one)
            .unwrap();
        for name in [TOLD, PLAIN] {
            let mut runs = Runs::new(name, &desk.store, RIGHT);
            if let Runs::Evolution(one) = &mut runs {
                sessions.begin_evolution(&desk.repo, one).unwrap();
            }
            for value in VALUES {
                runs.observe(&mut desk.store, value);
            }
            runs.settle(&desk.store);
            desk.save(name, &mut runs);
        }
    }
}
/// All that the rows of a session say, as v0.10.1 and v0.9.0 read them.
fn said(file: &Path, name: &str) -> Values {
    let db = Connection::open(file).unwrap();
    let mut find = db
        .prepare(
            "SELECT p.node,p.first,p.until,r.value FROM knotrail_placed p
             JOIN knotrail_session s ON s.id=p.session JOIN knotrail_result r ON r.number=p.result
             WHERE s.name=?1 AND r.kind=0",
        )
        .unwrap();
    let columns = |r: &rusqlite::Row<'_>| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?));
    let rows = find.query_map([name], columns).unwrap();
    let mut all = Values::new();
    for (node, first, until, value) in rows.map(Result::<(i64, i64, i64, Vec<u8>), _>::unwrap) {
        // A row without an end speaks for ticks to come as well.
        for tick in first..until.min(16) {
            let bits = u64::from_le_bytes(value[..].try_into().unwrap());
            assert!(all.insert((tick as u64, node as u64), bits).is_none());
        }
    }
    all
}
/// The same history without any file.
fn right(name: &str, step: Step) -> Values {
    let mut store = Store::new();
    first().admit(&mut store).unwrap();
    let mut runs = Runs::new(name, &store, RIGHT);
    for value in VALUES {
        runs.observe(&mut store, value);
    }
    if matches!(step, Tick | Both) {
        runs.observe(&mut store, 1.5);
    }
    if matches!(step, Correct | Both) {
        runs.correct(&mut store);
    }
    runs.settle(&store);
    values(runs.session())
}
fn copied(as_name: &str) -> (Scratch, PathBuf) {
    let scratch = Scratch::new();
    let file = scratch.0.join(as_name);
    fs::copy(Path::new("tests/data").join(FILE), &file).unwrap();
    (scratch, file)
}
/// Leave the file for v0.10.1 to read.
fn hand_over(file: &Path, as_name: &str) {
    let Ok(dir) = env::var("FILES") else {
        return;
    };
    let db = Connection::open(file).unwrap();
    let busy = db.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |r| {
        r.get::<_, i64>(0)
    });
    assert_eq!(busy.unwrap(), 0);
    // The database, and its packs, which begin with its name.
    let own = file.file_name().unwrap().to_str().unwrap();
    for one in fs::read_dir(file.parent().unwrap()).unwrap() {
        let path = one.unwrap().path();
        let rest = path
            .file_name()
            .and_then(|name| name.to_str()?.strip_prefix(own));
        if let Some(rest) = rest.filter(|rest| rest.is_empty() || rest.ends_with(".pack")) {
            fs::copy(&path, Path::new(&dir).join(format!("{as_name}{rest}"))).unwrap();
        }
    }
}
fn named(name: &str, step: Step, drift: u64) -> String {
    let whose = if drift == GONE { "gone" } else { "right" };
    format!("{name}-{step:?}-{whose}.db")
}
/// What is done with one of them. With an operation that is gone nothing can be computed, so
/// a tick or a correction waits until somebody asks, and an evolution cannot learn at all.
fn cases() -> Vec<(&'static str, Step, u64)> {
    let mut all = vec![];
    for name in [TOLD, PLAIN] {
        for step in [Nothing, Settle, Tick, Correct, Both] {
            all.push((name, step, RIGHT));
            if step == Nothing || name == PLAIN && step != Settle {
                all.push((name, step, GONE));
            }
        }
    }
    all
}
/// **A save leaves every row that nothing new can reach, and no other one.** So also the one
/// that changes nothing. What stays is what v0.10.1 computed, and right.
#[test]
fn a_save_leaves_what_holds_before_its_first_change() {
    for (name, step, drift) in cases() {
        let at = named(name, step, drift);
        let (_scratch, file) = copied(&at);
        let other = if name == TOLD { PLAIN } else { TOLD };
        let (before, others) = (said(&file, name), said(&file, other));
        assert!(before.len() > 20 && others.len() > 20, "{at}");
        let mut desk = Desk::open(&file);
        let options = Options {
            evaluation: Evaluation::OnDemand,
            ..LIMITS
        };
        let mut runs = desk.saved(name, drift, if drift == GONE { options } else { LIMITS });
        match step {
            Nothing => (),
            Settle => runs.settle(&desk.store),
            Tick => runs.observe(&mut desk.store, 1.5),
            Correct => runs.correct(&mut desk.store),
            Both => {
                runs.observe(&mut desk.store, 1.5);
                desk.save(name, &mut runs);
                runs.correct(&mut desk.store);
            }
        }
        // Once more changes nothing.
        for _ in 0..2 {
            desk.save(name, &mut runs);
            let mut expected = before.clone();
            expected.retain(|(tick, _), _| *tick < step.reaches());
            assert_eq!(said(&file, name), expected, "{at}");
            assert_eq!(said(&file, other), others, "{at}");
        }
        let right = right(name, step);
        let stays = said(&file, name);
        let is_right = |(place, bits): (&(u64, u64), &u64)| {
            place.0 >= runs.session().ticks() || right.get(place) == Some(bits)
        };
        assert!(stays.iter().all(is_right), "{at}");
        Repository::check_sessions(&file).unwrap();
        drop(runs);
        hand_over(&desk.file, &at);
    }
}
/// Another method for an occurrence can give another result, and v0.10.1 takes a row for one of
/// the methods that the session was saved with last. So none of the old rows stays.
#[test]
fn no_row_stays_for_other_methods() {
    let (_scratch, file) = copied("graph");
    let mut desk = Desk::open(&file);
    let mut ops = pupil(RIGHT);
    ops.method = Some((3, [7; 32]));
    let opened = desk
        .sessions
        .open(&desk.repo, PLAIN, ops, &desk.store, LIMITS);
    let mut runs = Runs::Session(opened.unwrap().unwrap());
    let others = said(&file, TOLD);
    desk.save(PLAIN, &mut runs);
    assert_eq!(
        (said(&file, PLAIN), said(&file, TOLD)),
        (Values::new(), others)
    );
    Repository::check_sessions(&file).unwrap();
}
/// The rows are there after a compaction and in a backup, also behind a save.
#[test]
fn a_compaction_and_a_backup_keep_the_rows() {
    let (scratch, file) = copied("graph");
    let before = [TOLD, PLAIN].map(|name| said(&file, name));
    let mut desk = Desk::open(&file);
    let whole = desk.repo.load(Verify::Now).unwrap();
    desk.repo.compact(&whole, &[], 1 << 20).unwrap();
    let copy = scratch.0.join("copy");
    drop(desk.repo.backup(&copy).unwrap());
    for (file, as_name) in [(file, "compacted.db"), (copy, "backup.db")] {
        let mut desk = Desk::open(&file);
        for name in [TOLD, PLAIN] {
            let mut runs = desk.saved(name, GONE, LIMITS);
            desk.save(name, &mut runs);
        }
        assert_eq!([TOLD, PLAIN].map(|name| said(&file, name)), before);
        Repository::check_sessions(&file).unwrap();
        hand_over(&file, as_name);
    }
}
#[test]
#[ignore = "makes the file, in v0.10.1"]
fn make() {
    Desk::left(&PathBuf::from(env::var("FILES").unwrap()).join(FILE));
}
/// Every value that the file still has is served, and it is the right one.
#[test]
#[ignore = "reads what the steps left, in v0.10.1"]
fn read() {
    let dir = PathBuf::from(env::var("FILES").unwrap());
    let mut files = vec![
        (FILE.to_string(), TOLD, Nothing),
        (FILE.to_string(), PLAIN, Nothing),
    ];
    for whole in ["compacted.db", "backup.db"] {
        files.extend([TOLD, PLAIN].map(|name| (whole.to_string(), name, Nothing)));
    }
    let steps = cases().into_iter();
    files.extend(steps.map(|(name, step, drift)| (named(name, step, drift), name, step)));
    for (file, name, step) in files {
        let mut desk = Desk::open(&dir.join(&file));
        let runs = desk.saved(name, GONE, LIMITS);
        let (served, right) = (values(runs.session()), right(name, step));
        let ticks = runs.session().ticks();
        let there = said(&desk.file, name).into_keys();
        let there = there.filter(|(tick, _)| *tick < ticks).count();
        let wrong = served
            .iter()
            .filter(|(place, bits)| right.get(place) != Some(bits));
        let wrong = wrong.count();
        println!(
            "{file} {name}: {ticks} ticks, {there} in rows, {} served, {wrong} wrong",
            served.len()
        );
        assert_eq!((served.len(), wrong), (there, 0), "{file} {name}");
    }
}
