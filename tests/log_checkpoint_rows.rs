#![cfg(all(feature = "compute", feature = "sqlite"))]
//! The rows of checkpoints are under no sum. One that is lost, there twice or in the
//! place of another one can cost time, and one that was kept is there.
#[allow(dead_code)]
mod learning;
#[allow(dead_code)]
mod logged;
#[path = "saved/scratch.rs"]
mod scratch;

use knotrail::{
    compute::{
        tables::{audit, create, keep, load, save, Failed},
        *,
    },
    ordered2::{Graph, Store},
};
use learning::{base, build, LIMITS};
use logged::{bring_back, seen, Bits, Pupil, Seen, LINEAGE, PROMPT, WAITS};
use rusqlite::{Connection, Transaction};
use scratch::Scratch;
use std::{
    fs,
    path::{Path, PathBuf},
};

const NAMES: [&str; 2] = ["pupil", "other"];
const MARKS: usize = 3;
const FREE: Budget = Budget::UNLIMITED;

fn within<T>(
    db: &mut Connection,
    run: impl FnOnce(&Transaction<'_>) -> Result<T, Failed>,
) -> Result<T, Failed> {
    let tx = db.transaction()?;
    let done = run(&tx)?;
    tx.commit()?;
    Ok(done)
}
fn connect(file: &Path) -> Connection {
    let db = Connection::open(file).unwrap();
    db.execute_batch("PRAGMA synchronous=OFF").unwrap();
    db
}
fn read(db: &mut Connection, name: &str) -> Log {
    let log = within(db, |tx| load(tx, &LINEAGE, name));
    log.unwrap().unwrap()
}
fn put(db: &mut Connection, name: &str, e: &mut Evolution<Pupil>) {
    let saved = within(db, |tx| save(tx, &LINEAGE, name, &Bits, e.session(), None));
    e.hand_over(saved.unwrap()).unwrap();
}
fn last(log: &Log) -> u64 {
    log.entries().len() as u64 - 1
}
fn verify(log: &Log, entry: u64, store: &mut Store<'_>) -> Result<Receipt, String> {
    let ops = Pupil::default();
    let verified = log.verify_evolution(entry, ops, &Bits, store, LIMITS, FREE);
    verified.map_err(|why| format!("{why:?}"))
}
/// Two evolutions that were told the same, each with checkpoints that count and with
/// one more that only its log names so far.
struct Desk {
    scratch: Scratch,
    store: Store<'static>,
    is: [Seen; 2],
    /// The entries of the checkpoints that count, which are the same in both.
    marks: [u64; MARKS],
    next: [Checkpoint; 2],
}
impl Desk {
    fn new() -> Self {
        let scratch = Scratch::new();
        let mut db = connect(&scratch.0.join("whole.db"));
        within(&mut db, create).unwrap();
        let mut store = Store::new();
        let first = build(&mut store, &[], &base(0.0));
        let mut marks = [0; MARKS];
        let made = NAMES.map(|name| {
            let graph = Graph::open(&store, first).unwrap();
            let mut e = Evolution::new(Pupil::default(), &graph, LIMITS).unwrap();
            for (mark, value) in marks.iter_mut().zip([1.0, 0.75, 0.375]) {
                let values = [(PROMPT, value), (WAITS, 1.0)];
                e.observe(&mut store, values).unwrap();
                put(&mut db, name, &mut e);
                let checkpoint = e.checkpoint(&store, &Bits).unwrap();
                put(&mut db, name, &mut e);
                within(&mut db, |tx| keep(tx, &LINEAGE, name, &checkpoint)).unwrap();
                let log = read(&mut db, name);
                *mark = last(&log);
                let receipt = verify(&log, *mark, &mut store).unwrap();
                assert_eq!(e.admit(&receipt), Ok(true));
            }
            let values = [(PROMPT, 0.25), (WAITS, 1.0)];
            e.observe(&mut store, values).unwrap();
            put(&mut db, name, &mut e);
            let next = e.checkpoint(&store, &Bits).unwrap();
            put(&mut db, name, &mut e);
            e.settle(&store).unwrap();
            (seen(e.session()), next)
        });
        let [(one, a), (other, b)] = made;
        Self {
            scratch,
            store,
            is: [one, other],
            marks,
            next: [a, b],
        }
    }
    /// A copy to damage.
    fn copy(&self) -> PathBuf {
        let to = self.scratch.0.join("damaged.db");
        fs::copy(self.scratch.0.join("whole.db"), &to).unwrap();
        to
    }
}
/// Put the entries of the index of checkpoints in another order. All of them are
/// still there, but a search can go past one.
fn reorder(file: &Path, order: &[usize]) {
    const PAGE: usize = 4096;
    /// Of a page that has no page below it. Behind it are the places of the entries.
    const HEADER: usize = 8;
    const ROOT: &str = "SELECT rootpage FROM sqlite_schema
        WHERE type='index' AND tbl_name='knotrail_checkpoint'";
    let root: i64 = connect(file).query_row(ROOT, [], |r| r.get(0)).unwrap();
    let mut bytes = fs::read(file).unwrap();
    let page = &mut bytes[PAGE * (root as usize - 1)..][..PAGE];
    assert_eq!((page[0], usize::from(page[4])), (10, order.len()));
    let places = page[HEADER..][..2 * order.len()].to_vec();
    for (at, from) in order.iter().enumerate() {
        page[HEADER + 2 * at..][..2].copy_from_slice(&places[2 * from..][..2]);
    }
    fs::write(file, bytes).unwrap();
}
fn orders(left: Vec<usize>) -> Vec<Vec<usize>> {
    if left.is_empty() {
        return vec![vec![]];
    }
    let begin = |first: usize| {
        let rest = left.iter().copied().filter(move |other| *other != first);
        let rest = orders(rest.collect());
        rest.into_iter()
            .map(move |rest| [vec![first], rest].concat())
    };
    left.iter().copied().flat_map(begin).collect()
}
/// Keeping is refused, or whoever loads the log finds the checkpoint.
#[test]
fn a_checkpoint_that_was_kept_is_there() {
    let mut desk = Desk::new();
    let (mut kept, mut refused, mut gone) = (0, 0, vec![]);
    for order in orders((0..NAMES.len() * MARKS).collect()) {
        for (name, next) in NAMES.iter().zip(&desk.next) {
            let file = desk.copy();
            reorder(&file, &order);
            let mut db = connect(&file);
            if within(&mut db, |tx| keep(tx, &LINEAGE, name, next)).is_err() {
                refused += 1;
                continue;
            }
            kept += 1;
            drop(db);
            let log = read(&mut connect(&file), name);
            if verify(&log, last(&log), &mut desk.store).is_err() {
                gone.push(format!("{name} {order:?}"));
            }
        }
    }
    println!("{kept} kept, {refused} refused");
    assert!(gone.is_empty(), "{} of {kept}: {:?}", gone.len(), gone[0]);
    assert!(kept > 0);
}
/// What stands in the rows changes neither which checkpoints count nor any result.
/// Only one that is whole and in its own place is gone on from.
#[test]
fn lost_doubled_and_exchanged_rows_only_cost_time() {
    /// One row for each checkpoint is no longer enforced.
    const LOOSE: &str = "CREATE TABLE loose AS SELECT * FROM knotrail_checkpoint;
        DROP TABLE knotrail_checkpoint;
        ALTER TABLE loose RENAME TO knotrail_checkpoint;";
    let mut desk = Desk::new();
    let marks = desk.marks;
    let [first, _, latest] = marks;
    let exchange = |a: (i64, u64), b: (i64, u64)| {
        let of = |(session, number)| {
            format!("(SELECT content FROM loose WHERE session={session} AND number={number})")
        };
        let set = |(session, number): (i64, u64), from: String| {
            format!(
                "UPDATE knotrail_checkpoint SET content={from}
                 WHERE session={session} AND number={number};"
            )
        };
        let copy = "CREATE TABLE loose AS SELECT * FROM knotrail_checkpoint;";
        [copy, &set(a, of(b)), &set(b, of(a)), "DROP TABLE loose;"].concat()
    };
    let twice = |change: &str, order: &str| {
        format!(
            "{LOOSE} INSERT INTO knotrail_checkpoint
             SELECT session,number,{change} FROM knotrail_checkpoint;
             CREATE TABLE sorted AS SELECT * FROM knotrail_checkpoint ORDER BY {order};
             DROP TABLE knotrail_checkpoint;
             ALTER TABLE sorted RENAME TO knotrail_checkpoint;"
        )
    };
    let from = |entry| [Some(entry); 2];
    for (damage, goes_on_from) in [
        (String::new(), from(latest)),
        (
            format!("DELETE FROM knotrail_checkpoint WHERE session=1 AND number={latest}"),
            [Some(marks[1]), Some(latest)],
        ),
        ("DELETE FROM knotrail_checkpoint".into(), [None; 2]),
        (twice("content", "number"), from(latest)),
        (twice("content", "number DESC"), from(latest)),
        // The other one of the two is damaged.
        (twice("zeroblob(9)", "length(content) DESC"), from(latest)),
        // The same place in the log of the other session.
        (exchange((1, latest), (2, latest)), from(marks[1])),
        (exchange((1, first), (1, latest)), [None, Some(latest)]),
        (exchange((1, first), (2, latest)), [None, Some(marks[1])]),
        (
            "UPDATE knotrail_checkpoint SET session=session+2;
             UPDATE knotrail_checkpoint SET session=5-session"
                .into(),
            [None; 2],
        ),
        (
            "UPDATE knotrail_checkpoint SET number=number+1000".into(),
            [None; 2],
        ),
        (
            "UPDATE knotrail_checkpoint SET number=-number".into(),
            [None; 2],
        ),
    ] {
        let file = desk.copy();
        let mut db = connect(&file);
        db.execute_batch(&damage).unwrap();
        for (at, name) in NAMES.iter().enumerate() {
            let what = format!("{name}: {damage}");
            let log = read(&mut db, name);
            let counts: Vec<u64> = log
                .standings()
                .unwrap()
                .iter()
                .filter(|standing| standing.has_authority())
                .map(|standing| standing.entry)
                .collect();
            assert_eq!(counts, marks, "{what}");
            let serving = log.serving(None).unwrap();
            assert_eq!(serving.goes_on_from, goes_on_from[at], "{what}");
            let audited = within(&mut db, |tx| audit(tx, &LINEAGE, name)).unwrap();
            assert_eq!(audited, serving, "{what}");
            let store = &mut desk.store;
            let made = log.evolution(Pupil::default(), &Bits, store, LIMITS, FREE);
            let mut made = made.unwrap_or_else(|why| panic!("{what}: {why:?}"));
            made.settle(store).unwrap();
            bring_back(&mut made, store);
            assert!(seen(made.session()) == desk.is[at], "{what}");
        }
    }
}
