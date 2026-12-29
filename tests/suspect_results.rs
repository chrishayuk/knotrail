#![cfg(all(feature = "compute", feature = "sqlite"))]
#![allow(unexpected_cfgs)]
//! **Results that a save would have to drop because nobody vouches for them are dropped by
//! nobody but the user.** v0.9.0 does not know what was found to be wrong, and v0.10.0 and
//! v0.10.1 could share results of an evolution in doubt. They can be the only copy there is, if
//! their operation is gone. So every save into such a file is refused before it writes anything,
//! and the session is as it was. A file in which nothing was found to be wrong is never refused.
//!
//! Some files in `tests/data` were made by this file in released versions:
//! `RUSTFLAGS="--cfg older" FILES=... cargo test --all-features --test suspect_results --
//! --ignored make` for `left-0.10.1.db`, and `go_on` once in v0.9.0, v0.10.0 and v0.10.1 for
//! `healthy.db`, in v0.9.0 with `--cfg v09` as well.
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
/// Nothing was refuted here, and v0.9.0, v0.10.0 and v0.10.1 wrote into it, in this order.
const HEALTHY: &str = "healthy.db";
/// An evolution that was told of the refutation before its first tick.
const TOLD: &str = "told";
/// A session that does not learn.
const PLAIN: &str = "plain";
const RIGHT: u64 = 0;
/// Every operation refuses with this, as if it were gone.
const GONE: u64 = u64::MAX;
const VALUES: [f64; 4] = [0.25, 1.0, 0.5, 0.75];
/// What each later tick observes.
const MORE: f64 = 1.5;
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
    repo: Repository,
    store: Store<'static>,
    sessions: Arc<Sessions<Bits>>,
}
impl Desk {
    fn open(file: &Path) -> Self {
        let mut repo = Repository::open(file, Durability::System).unwrap();
        let sessions = Arc::new(Sessions::of(&mut repo, Bits, 1 << 24).unwrap());
        Self {
            store: repo.load(Verify::OnRead).unwrap(),
            repo,
            sessions,
        }
    }
    fn save(&mut self, name: &str, runs: &mut Runs) -> Result<(), tables::Failed> {
        let repo = &mut self.repo;
        match runs {
            Runs::Evolution(one) => self.sessions.save_evolution(repo, name, one),
            Runs::Session(one) => self.sessions.save(repo, name, one),
        }
    }
    fn forget(&mut self) {
        let sessions = self.sessions.clone();
        sessions.forget_results(&mut self.repo).unwrap();
    }
    fn saved(&mut self, name: &str, drift: u64) -> Runs {
        let (sessions, repo, store) = (&self.sessions, &self.repo, &mut self.store);
        let ops = pupil(drift);
        match name {
            TOLD => {
                let opened = sessions.open_evolution(repo, name, ops, store, LIMITS);
                Runs::Evolution(opened.unwrap().unwrap())
            }
            _ => {
                let opened = sessions.open(repo, name, ops, store, LIMITS);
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
                #[cfg(not(v09))]
                sessions.begin_evolution(&desk.repo, one).unwrap();
            }
            for value in VALUES {
                runs.observe(&mut desk.store, value);
            }
            runs.settle(&desk.store);
            desk.save(name, &mut runs).unwrap();
        }
    }
}
/// Every row of every table, but not what SQLite keeps for itself.
fn everything(file: &Path) -> Vec<(String, Vec<rusqlite::types::Value>)> {
    let db = Connection::open(file).unwrap();
    let tables = "SELECT name FROM sqlite_schema WHERE type='table' ORDER BY name";
    let mut tables = db.prepare(tables).unwrap();
    let names = tables.query_map([], |r| r.get(0)).unwrap();
    let mut all = vec![];
    for name in names.map(Result::<String, _>::unwrap) {
        let mut find = db.prepare(&format!("SELECT * FROM {name}")).unwrap();
        let columns = find.column_count();
        let row = |r: &rusqlite::Row<'_>| (0..columns).map(|n| r.get(n)).collect();
        let rows = find.query_map([], row).unwrap();
        all.extend(rows.map(|row| (name.clone(), row.unwrap())));
    }
    all
}
fn count(file: &Path, table: &str) -> i64 {
    let db = Connection::open(file).unwrap();
    let count = format!("SELECT count(*) FROM {table}");
    db.query_row(&count, [], |r| r.get(0)).unwrap()
}
/// The same history without any file, with so many ticks more.
fn right(name: &str, more: usize) -> Values {
    let mut store = Store::new();
    first().admit(&mut store).unwrap();
    let mut runs = Runs::new(name, &store, RIGHT);
    for value in VALUES.into_iter().chain([MORE].repeat(more)) {
        runs.observe(&mut store, value);
    }
    runs.settle(&store);
    values(runs.session())
}
fn copied(name: &str) -> (Scratch, PathBuf) {
    let scratch = Scratch::new();
    let file = scratch.0.join("graph");
    fs::copy(Path::new("tests/data").join(name), &file).unwrap();
    (scratch, file)
}
/// Leave the file for v0.10.1 to read.
fn hand_over(file: &Path) {
    let Ok(dir) = env::var("FILES") else {
        return;
    };
    let db = Connection::open(file).unwrap();
    let busy = db.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |r| r.get(0));
    assert_eq!(busy, Ok(0));
    fs::copy(file, Path::new(&dir).join("refused.db")).unwrap();
}
/// What the released versions cannot do.
#[cfg(not(older))]
mod now {
    use super::*;
    fn is_refused(done: Result<(), tables::Failed>, at: &str) {
        assert!(
            matches!(done, Err(tables::Failed::Suspect)),
            "{at}: {done:?}"
        );
    }
    /// **Every way to save is refused, and changes no row of any table.** That includes one that
    /// changes nothing, with an operation that is gone.
    #[test]
    fn no_way_to_save_changes_anything() {
        let (_scratch, file) = copied(FILE);
        let before = everything(&file);
        let mut desk = Desk::open(&file);
        assert!(Repository::has_suspect_results(&file).unwrap());
        for name in [TOLD, PLAIN] {
            let mut same = desk.saved(name, GONE);
            is_refused(desk.save(name, &mut same), name);
            let mut more = desk.saved(name, RIGHT);
            more.observe(&mut desk.store, MORE);
            is_refused(desk.save(name, &mut more), name);
            let mut new = Runs::new(name, &desk.store, RIGHT);
            is_refused(desk.save("new", &mut new), "new");
            // On a branch, and with a checkpoint.
            more.settle(&desk.store);
            let (sessions, repo) = (desk.sessions.clone(), &mut desk.repo);
            match &mut more {
                Runs::Evolution(one) => {
                    is_refused(
                        sessions.save_evolution_on(repo, name, Some("other"), one),
                        name,
                    );
                }
                Runs::Session(one) => {
                    is_refused(sessions.save_on(repo, name, Some("other"), one), name);
                }
            }
            // Only what was saved gets a checkpoint.
            let mut marked = desk.saved(name, RIGHT);
            let (sessions, repo) = (desk.sessions.clone(), &mut desk.repo);
            match &mut marked {
                Runs::Evolution(one) => {
                    let checkpoint = one.checkpoint(&desk.store, &Bits).unwrap();
                    let done = sessions.save_evolution_checkpoint(repo, name, one, &checkpoint);
                    is_refused(done, name);
                }
                Runs::Session(one) => {
                    let graph = Graph::open(&desk.store, first().pin()).unwrap();
                    let checkpoint = one.checkpoint(&graph, &Bits).unwrap();
                    is_refused(sessions.save_checkpoint(repo, name, one, &checkpoint), name);
                }
            }
            assert!(everything(&file) == before, "{name}");
        }
        // One that is begun with corrections, and a save in a transaction of the caller.
        let (sessions, ops) = (desk.sessions.clone(), pupil(RIGHT));
        let begun =
            sessions.begin_corrected(&desk.repo, "refuted", [], ops, &mut desk.store, LIMITS);
        let mut corrected = begun.unwrap().unwrap().evolution;
        let done = sessions.save_evolution(&mut desk.repo, "corrected", &mut corrected);
        is_refused(done, "corrected");
        let lineage = desk.repo.lineage();
        let Runs::Session(mut plain) = desk.saved(PLAIN, RIGHT) else {
            unreachable!()
        };
        let graph = Graph::open(&desk.store, first().pin()).unwrap();
        plain.observe(&graph, told(MORE)).unwrap();
        let mut db = Connection::open(&file).unwrap();
        let tx = db.transaction().unwrap();
        let done = tables::save(&tx, &lineage, PLAIN, &Bits, &plain, None);
        is_refused(done.map(|_| ()), "tables::save");
        drop(tx);
        drop(db);
        assert!(everything(&file) == before);
        Repository::check_sessions(&file).unwrap();
        // Everything can still be read, here without the values and in v0.10.1 with them.
        assert_eq!(
            desk.saved(TOLD, GONE).session().ticks(),
            VALUES.len() as u64
        );
        drop(desk);
        hand_over(&file);
    }
    /// **The session that was refused is saved after `forget_results`,** also if another process
    /// calls that. It lost nothing meanwhile.
    #[test]
    fn the_same_session_is_saved_afterwards() {
        for by_another in [false, true] {
            for name in [TOLD, PLAIN] {
                let (_scratch, file) = copied(FILE);
                let mut desk = Desk::open(&file);
                let mut runs = desk.saved(name, RIGHT);
                for _ in 0..2 {
                    runs.observe(&mut desk.store, MORE);
                    is_refused(desk.save(name, &mut runs), name);
                }
                match by_another {
                    true => Desk::open(&file).forget(),
                    false => desk.forget(),
                }
                assert!(!Repository::has_suspect_results(&file).unwrap());
                desk.save(name, &mut runs).unwrap();
                runs.settle(&desk.store);
                desk.save(name, &mut runs).unwrap();
                assert_eq!(values(runs.session()), right(name, 2), "{name}");
                let mut again = Desk::open(&file).saved(name, RIGHT);
                again.settle(&Desk::open(&file).store);
                assert_eq!(values(again.session()), right(name, 2), "{name}");
                assert!(count(&file, "knotrail_result") > 0, "they are shared again");
                Repository::check_sessions(&file).unwrap();
            }
        }
    }
    /// **A finding that waits is not lost.** If it were, nothing would be in doubt afterwards.
    #[test]
    fn a_finding_waits_until_it_can_be_saved() {
        let (_scratch, file) = copied(FILE);
        // One with a checkpoint that the broken operation made and confirmed.
        let mut desk = Desk::open(&file);
        desk.forget();
        let Runs::Session(mut session) = Runs::new("wrong", &desk.store, 1) else {
            unreachable!()
        };
        let graph = Graph::open(&desk.store, first().pin()).unwrap();
        session.observe(&graph, told(MORE)).unwrap();
        session.settle(&graph).unwrap();
        let sessions = desk.sessions.clone();
        sessions
            .save(&mut desk.repo, "wrong", &mut session)
            .unwrap();
        let checkpoint = session.checkpoint(&graph, &Bits).unwrap();
        sessions
            .save_checkpoint(&mut desk.repo, "wrong", &mut session, &checkpoint)
            .unwrap();
        // It is found out. Then somebody writes who does not know of the first refutation.
        let log = sessions.log(&desk.repo, "wrong").unwrap().unwrap();
        let entry = log.entries().last().unwrap().number();
        let ops = pupil(RIGHT);
        let receipt = log.verify_session(entry, ops, &Bits, &desk.store, LIMITS, FREE);
        let receipt = receipt.unwrap();
        assert!(receipt.finding.is_some());
        let db = Connection::open(&file).unwrap();
        db.execute(
            "UPDATE knotrail_doubt SET digest=zeroblob(32) WHERE owner=x''",
            [],
        )
        .unwrap();
        drop(db);
        let before = everything(&file);
        session.admit(&receipt).unwrap();
        for _ in 0..2 {
            is_refused(
                sessions.save(&mut desk.repo, "wrong", &mut session),
                "finding",
            );
        }
        assert!(everything(&file) == before);
        desk.forget();
        sessions
            .save(&mut desk.repo, "wrong", &mut session)
            .unwrap();
        let log = sessions.log(&desk.repo, "wrong").unwrap().unwrap();
        assert!(!log.standings().unwrap()[0].has_authority());
        // And it puts the evolution in doubt that was told of the one before.
        let Runs::Evolution(told) = desk.saved(TOLD, RIGHT) else {
            unreachable!()
        };
        assert_eq!(told.trust(), Trust::Doubtful);
    }
    /// What compaction and backup make of such a file is refused and can be read as well.
    #[test]
    fn a_compacted_file_and_a_backup_are_refused_too() {
        let (scratch, file) = copied(FILE);
        let results = ["knotrail_result", "knotrail_placed"].map(|table| count(&file, table));
        assert!(results.iter().all(|count| *count > 0));
        let mut desk = Desk::open(&file);
        let whole = desk.repo.load(Verify::Now).unwrap();
        desk.repo.compact(&whole, &[], 1 << 20).unwrap();
        let copy = scratch.0.join("copy");
        drop(desk.repo.backup(&copy).unwrap());
        for file in [file, copy] {
            let mut desk = Desk::open(&file);
            for name in [TOLD, PLAIN] {
                let mut runs = desk.saved(name, GONE);
                is_refused(desk.save(name, &mut runs), name);
            }
            let there = ["knotrail_result", "knotrail_placed"].map(|table| count(&file, table));
            assert_eq!(there, results);
            assert!(Repository::has_suspect_results(&file).unwrap());
            Repository::check_sessions(&file).unwrap();
        }
    }
    /// These are results that this version vouched for, after something was found to be wrong.
    /// Whatever is damaged then, a save that is refused changes nothing, and drops nothing that
    /// nobody vouches for any more.
    #[test]
    fn damage_after_a_refutation_drops_nothing_by_itself() {
        for harm in [
            "UPDATE knotrail_result SET digest=x'00'",
            "UPDATE knotrail_result SET digest=zeroblob(32)",
            "DELETE FROM knotrail_result WHERE number=(SELECT max(number) FROM knotrail_result)",
            "UPDATE knotrail_derived SET digest=x'00' WHERE session=0",
            "DELETE FROM knotrail_derived WHERE session=0",
        ] {
            let (_scratch, file) = copied(FILE);
            let mut desk = Desk::open(&file);
            desk.forget();
            let mut runs = desk.saved(PLAIN, RIGHT);
            runs.observe(&mut desk.store, MORE);
            desk.save(PLAIN, &mut runs).unwrap();
            assert!(count(&file, "knotrail_result") > 0);
            assert!(!Repository::has_suspect_results(&file).unwrap());
            let db = Connection::open(&file).unwrap();
            db.execute_batch("PRAGMA ignore_check_constraints=1")
                .unwrap();
            db.execute_batch(harm).unwrap();
            drop(db);
            let before = everything(&file);
            runs.observe(&mut desk.store, MORE);
            is_refused(desk.save(PLAIN, &mut runs), harm);
            is_refused(
                Desk::open(&file).save("new", &mut Runs::new(PLAIN, &desk.store, RIGHT)),
                harm,
            );
            assert!(everything(&file) == before, "{harm}");
            assert!(Repository::has_suspect_results(&file).unwrap(), "{harm}");
            desk.forget();
            desk.save(PLAIN, &mut runs).unwrap();
            runs.settle(&desk.store);
            assert_eq!(values(runs.session()), right(PLAIN, 2), "{harm}");
            Repository::check_sessions(&file).unwrap();
        }
    }
    /// The list of refutations is lost and no log names one, but a session has a row, which is
    /// only written after one. So nobody can say whether anything was refuted.
    #[test]
    fn if_nobody_knows_what_was_refuted_the_file_says_so_too() {
        let (_scratch, file) = copied(HEALTHY);
        let db = Connection::open(&file).unwrap();
        let harm = "DELETE FROM knotrail_doubt;
            INSERT INTO knotrail_doubt VALUES(zeroblob(32),x'00',zeroblob(32))";
        db.execute_batch(harm).unwrap();
        drop(db);
        let before = everything(&file);
        let mut desk = Desk::open(&file);
        let mut new = Runs::new(PLAIN, &desk.store, RIGHT);
        is_refused(desk.save("new", &mut new), "nobody knows");
        assert!(Repository::has_suspect_results(&file).unwrap());
        assert!(everything(&file) == before);
    }
    /// A session that does not learn is never in doubt as an evolution is, and may have rows
    /// after a refutation. So its file is not refused, not even to somebody who has to look at
    /// all sessions, whether it began before the refutation or after it.
    #[test]
    fn rows_of_a_session_that_does_not_learn_are_no_sign() {
        let (_scratch, file) = copied(FILE);
        let mut desk = Desk::open(&file);
        desk.forget();
        for name in [PLAIN, "new"] {
            let mut runs = match name {
                PLAIN => desk.saved(name, RIGHT),
                _ => Runs::new(name, &desk.store, RIGHT),
            };
            runs.observe(&mut desk.store, MORE);
            runs.settle(&desk.store);
            desk.save(name, &mut runs).unwrap();
            let placed = "SELECT count(*) FROM knotrail_placed
                JOIN knotrail_session ON knotrail_session.id=session WHERE name=?1";
            let db = Connection::open(&file).unwrap();
            let placed: i64 = db.query_row(placed, [name], |r| r.get(0)).unwrap();
            assert!(placed > 0, "{name}");
            assert!(!Repository::has_suspect_results(&file).unwrap(), "{name}");
            // Another handle knows of no save before its own.
            let mut other = Desk::open(&file);
            let mut told = other.saved(TOLD, RIGHT);
            other.save(TOLD, &mut told).unwrap();
        }
    }
    /// v0.9.0 has no such table, so a refutation that it saved itself is only in a log.
    #[test]
    fn without_the_table_the_logs_say_what_was_refuted() {
        for harm in ["DROP TABLE knotrail_doubt", "DELETE FROM knotrail_doubt"] {
            let (_scratch, file) = copied(FILE);
            let db = Connection::open(&file).unwrap();
            db.execute_batch(harm).unwrap();
            drop(db);
            let before = everything(&file);
            let mut desk = Desk::open(&file);
            for name in [TOLD, PLAIN] {
                is_refused(
                    desk.save("new", &mut Runs::new(name, &desk.store, RIGHT)),
                    harm,
                );
            }
            assert!(Repository::has_suspect_results(&file).unwrap());
            assert!(everything(&file) == before, "{harm}");
        }
    }
    /// **If nothing was found to be wrong nobody is refused,** whichever versions wrote. Nor if
    /// the results are damaged there: a save makes them again, as it always did.
    #[test]
    fn a_file_without_a_refutation_is_never_refused() {
        for harm in [
            "",
            "DROP TABLE IF EXISTS knotrail_doubt",
            "UPDATE knotrail_derived SET digest=zeroblob(32)",
            "DELETE FROM knotrail_derived",
            "UPDATE knotrail_result SET digest=zeroblob(32)",
            "DELETE FROM knotrail_result WHERE number%2=0",
            "UPDATE knotrail_derived SET turn=0 WHERE session=0",
        ] {
            let (_scratch, file) = copied(HEALTHY);
            Connection::open(&file)
                .unwrap()
                .execute_batch(harm)
                .unwrap();
            assert!(!Repository::has_suspect_results(&file).unwrap(), "{harm}");
            let mut desk = Desk::open(&file);
            for name in [TOLD, PLAIN] {
                let mut runs = desk.saved(name, RIGHT);
                let more = runs.session().ticks() as usize - VALUES.len();
                runs.observe(&mut desk.store, MORE);
                desk.save(name, &mut runs).unwrap();
                runs.settle(&desk.store);
                desk.save(name, &mut runs).unwrap();
                assert_eq!(
                    values(runs.session()),
                    right(name, more + 1),
                    "{harm} {name}"
                );
            }
            assert!(count(&file, "knotrail_result") > 0, "{harm}");
            Repository::check_sessions(&file).unwrap();
        }
    }
}
/// Run in one version after another, in any order. Each adds a tick to both, and begins them
/// if they are not there.
#[test]
#[ignore = "goes on with a file in which nothing is refuted"]
fn go_on() {
    let file = PathBuf::from(env::var("FILES").unwrap()).join(HEALTHY);
    let is_new = !file.exists();
    if is_new {
        let mut repo = Repository::create(&file, Durability::System).unwrap();
        repo.publish("base", &first(), &[]).unwrap();
    }
    let mut desk = Desk::open(&file);
    for name in [TOLD, PLAIN] {
        let mut runs = match is_new {
            true => Runs::new(name, &desk.store, RIGHT),
            false => desk.saved(name, RIGHT),
        };
        let values = if is_new { &VALUES[..] } else { &[MORE] };
        for value in values {
            runs.observe(&mut desk.store, *value);
        }
        runs.settle(&desk.store);
        desk.save(name, &mut runs).unwrap();
        let more = runs.session().ticks() as usize - VALUES.len();
        assert_eq!(self::values(runs.session()), right(name, more), "{name}");
    }
    let db = Connection::open(&file).unwrap();
    let busy = db.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |r| r.get(0));
    assert_eq!(busy, Ok(0));
}
#[test]
#[ignore = "makes the file, in v0.10.1"]
fn make() {
    Desk::left(&PathBuf::from(env::var("FILES").unwrap()).join(FILE));
}
/// Everything that was there before the refused saves is still served there, and right.
#[test]
#[ignore = "reads what was refused, in v0.10.1"]
fn read() {
    let mut desk = Desk::open(&PathBuf::from(env::var("FILES").unwrap()).join("refused.db"));
    for name in [TOLD, PLAIN] {
        let served = values(desk.saved(name, GONE).session());
        println!("{name}: {} values served", served.len());
        assert_eq!(served, right(name, 0), "{name}");
    }
}
