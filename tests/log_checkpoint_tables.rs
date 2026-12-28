#![cfg(all(feature = "compute", feature = "sqlite"))]
//! Checkpoints in SQLite: verified by one connection while another goes on, lost,
//! damaged, and compared with the rows of ticks.
#[allow(dead_code)]
mod learning;
#[allow(dead_code)]
mod logged;

use knotrail::{
    compute::{
        tables::{audit, create, keep, load, save, Failed},
        *,
    },
    ordered2::{Graph, Store},
    pin,
};
use learning::{base, build, Blown, LIMITS};
use logged::{bring_back, seen, Bits, Pupil, LINEAGE, PROMPT, WAITS};
use rusqlite::{params, Connection, Transaction};
use std::{env, fs, path::PathBuf, process};

/// A directory of its own, gone at the end.
struct Dir(PathBuf);
impl Dir {
    fn new(name: &str) -> Self {
        let dir = env::temp_dir().join(format!("knotrail-marks-{name}-{}", process::id()));
        _ = fs::remove_dir_all(&dir);
        fs::create_dir(&dir).unwrap();
        Self(dir)
    }
    fn connect(&self) -> Connection {
        let db = Connection::open(self.0.join("graph.db")).unwrap();
        db.execute_batch("PRAGMA journal_mode=WAL;").unwrap();
        db
    }
}
impl Drop for Dir {
    fn drop(&mut self) {
        _ = fs::remove_dir_all(&self.0);
    }
}
fn within<T>(
    db: &mut Connection,
    run: impl FnOnce(&Transaction<'_>) -> Result<T, Failed>,
) -> Result<T, Failed> {
    let tx = db.transaction()?;
    let done = run(&tx)?;
    tx.commit()?;
    Ok(done)
}
fn put(db: &mut Connection, e: &mut Evolution<Pupil>) {
    let saved = within(db, |tx| {
        save(tx, &LINEAGE, "pupil", &Bits, e.session(), None)
    });
    e.hand_over(saved.unwrap()).unwrap();
}
/// Make a checkpoint and keep it in the transaction that saves its entry.
fn mark(db: &mut Connection, store: &Store<'_>, e: &mut Evolution<Pupil>) -> Checkpoint {
    let checkpoint = e.checkpoint(store, &Bits).unwrap();
    let saved = within(db, |tx| {
        let saved = save(tx, &LINEAGE, "pupil", &Bits, e.session(), None)?;
        keep(tx, &LINEAGE, "pupil", &checkpoint)?;
        Ok(saved)
    });
    e.hand_over(saved.unwrap()).unwrap();
    checkpoint
}
fn read(db: &mut Connection) -> Log {
    within(db, |tx| load(tx, &LINEAGE, "pupil"))
        .unwrap()
        .unwrap()
}
fn begin() -> (Store<'static>, Evolution<Pupil>) {
    let mut store = Store::new();
    let first = build(&mut store, &[], &base(0.0));
    let graph = Graph::open(&store, first).unwrap();
    let e = Evolution::new(Pupil::default(), &graph, LIMITS).unwrap();
    (store, e)
}
fn observe(store: &mut Store<'_>, e: &mut Evolution<Pupil>, value: f64) {
    e.observe(store, [(PROMPT, value), (WAITS, 1.0)]).unwrap();
}
fn remake(log: &Log, store: &mut Store<'_>) -> Result<Evolution<Pupil>, Unmade<Blown>> {
    log.evolution(Pupil::default(), &Bits, store, LIMITS, Budget::UNLIMITED)
}
#[test]
fn one_connection_verifies_while_another_goes_on_learning() {
    let dir = Dir::new("two");
    let (mut learner, mut verifier) = (dir.connect(), dir.connect());
    within(&mut learner, create).unwrap();
    let (mut store, mut e) = begin();
    for value in [1.0, 0.75, 0.375] {
        observe(&mut store, &mut e, value);
    }
    put(&mut learner, &mut e);
    for corrects in [false, true] {
        mark(&mut learner, &store, &mut e);
        let log = read(&mut verifier);
        let entry = log.entries().len() as u64 - 1;
        // Between reading and comparing the learner saves more.
        observe(&mut store, &mut e, 0.625);
        if corrects {
            e.intervene(&mut store, 1, PROMPT, Some(0.5)).unwrap();
        }
        put(&mut learner, &mut e);
        // The verifier has the first commit and learns the others itself.
        let (mut own, _) = begin();
        let (ops, budget) = (Pupil::default(), Budget::UNLIMITED);
        let receipt = log.verify_evolution(entry, ops, &Bits, &mut own, LIMITS, budget);
        let receipt = receipt.unwrap();
        assert_eq!(receipt.finding, None);
        let expected = match corrects {
            true => Err(Unadmitted::Void),
            false => Ok(true),
        };
        assert_eq!(e.admit(&receipt), expected);
        observe(&mut store, &mut e, 0.25);
        put(&mut learner, &mut e);

        // A third one goes on, from the checkpoint if it holds.
        let log = read(&mut verifier);
        let holds = log.standings().unwrap().iter().any(Standing::has_authority);
        assert_eq!(holds, !corrects);
        let mut third = remake(&log, &mut store).unwrap();
        // One that has only the first commit starts at the beginning.
        let (mut far, _) = begin();
        let mut from_the_start = remake(&log, &mut far).unwrap();
        for _ in 0..2 {
            third.settle(&store).unwrap();
            from_the_start.settle(&far).unwrap();
            e.settle(&store).unwrap();
            bring_back(&mut third, &store);
            assert!(seen(third.session()) == seen(e.session()));
            assert!(seen(from_the_start.session()) == seen(e.session()));
            observe(&mut store, &mut third, 2.0);
            observe(&mut far, &mut from_the_start, 2.0);
            observe(&mut store, &mut e, 2.0);
        }
        put(&mut learner, &mut e);
        // Somebody else has gone on, so the third cannot save any more.
        let late = within(&mut verifier, |tx| {
            save(tx, &LINEAGE, "pupil", &Bits, third.session(), None)
        });
        assert!(late.is_err());
    }
}
#[test]
fn a_lost_or_damaged_checkpoint_only_costs_time() {
    let dir = Dir::new("lost");
    let mut db = dir.connect();
    within(&mut db, create).unwrap();
    let (mut store, mut e) = begin();
    observe(&mut store, &mut e, 1.0);
    // A checkpoint that no saved entry names is not kept.
    let (mut elsewhere, mut other) = begin();
    observe(&mut elsewhere, &mut other, 1.0);
    let (_, saved) = Log::of(LINEAGE, "pupil", &Bits, other.session()).unwrap();
    other.hand_over(saved).unwrap();
    let other = other.checkpoint(&elsewhere, &Bits).unwrap();
    put(&mut db, &mut e);
    let kept = within(&mut db, |tx| keep(tx, &LINEAGE, "pupil", &other));
    assert!(matches!(kept, Err(Failed::Store(_))), "{kept:?}");

    let checkpoint = mark(&mut db, &store, &mut e);
    // Nor one that another session made at the same place.
    let (mut elsewhere, mut other) = begin();
    observe(&mut elsewhere, &mut other, 0.5);
    let (_, saved) = Log::of(LINEAGE, "pupil", &Bits, other.session()).unwrap();
    other.hand_over(saved).unwrap();
    let other = other.checkpoint(&elsewhere, &Bits).unwrap();
    let kept = within(&mut db, |tx| keep(tx, &LINEAGE, "pupil", &other));
    assert!(matches!(kept, Err(Failed::Store(_))), "{kept:?}");
    let (ops, budget) = (Pupil::default(), Budget::UNLIMITED);
    let receipt = read(&mut db).verify_evolution(2, ops, &Bits, &mut store, LIMITS, budget);
    e.admit(&receipt.unwrap()).unwrap();
    observe(&mut store, &mut e, 0.75);
    put(&mut db, &mut e);
    e.settle(&store).unwrap();
    let is = seen(e.session());
    let bytes = checkpoint.as_bytes().to_vec();
    // With it, one tick is learned again, and two without it.
    let mut ran = vec![];
    let mut remakes = |db: &mut Connection| {
        let ops = Pupil::default();
        ops.burn_after(Some(1 << 30));
        let made = read(db).evolution(ops, &Bits, &mut store, LIMITS, Budget::UNLIMITED);
        let mut made = made.unwrap();
        let left = &made.session().operations().left;
        ran.push((1 << 30) - left.load(std::sync::atomic::Ordering::Relaxed));
        made.settle(&store).unwrap();
        bring_back(&mut made, &store);
        assert!(seen(made.session()) == is);
    };
    let end = bytes.len() - 1;
    for damage in [None, Some(0), Some(end / 2), Some(end)] {
        let mut now = bytes.clone();
        damage.into_iter().for_each(|at: usize| now[at] ^= 1);
        db.execute("UPDATE knotrail_checkpoint SET content=?1", params![now])
            .unwrap();
        remakes(&mut db);
    }
    db.execute("DELETE FROM knotrail_checkpoint", []).unwrap();
    remakes(&mut db);
    assert!(ran[1..].iter().all(|other| *other > ran[0]), "{ran:?}");
}
fn words(bytes: &[u8]) -> impl Iterator<Item = u64> + '_ {
    let words = bytes.as_chunks().0.iter();
    words.map(|word| u64::from_le_bytes(*word))
}
/// The entries name only the commit after the last tick. That of an earlier one
/// stands in its row. If all rows are there and add up, one that comes out on another
/// commit now shows that the learner is not deterministic.
#[test]
fn a_tick_that_ran_on_another_commit_is_named() {
    let dir = Dir::new("other");
    let mut db = dir.connect();
    within(&mut db, create).unwrap();
    let (mut store, mut e) = begin();
    for value in [1.0, 0.75, 0.375] {
        observe(&mut store, &mut e, value);
    }
    put(&mut db, &mut e);
    let columns = |r: &rusqlite::Row<'_>| Ok((r.get(0)?, r.get(1)?));
    let one = "SELECT content,digest FROM knotrail_tick WHERE tick=1";
    let (mut row, before): (Vec<u8>, Vec<u8>) = db.query_row(one, [], columns).unwrap();
    row[..32].fill(9);
    let mut covered = b"knotrail.tick.4".to_vec();
    covered.extend(read(&mut db).entries()[0].digest());
    covered.extend(1u64.to_le_bytes());
    covered.extend(&row);
    let now = pin(&covered);
    let change = "UPDATE knotrail_tick SET content=?1,digest=?2 WHERE tick=1";
    db.execute(change, params![row, now]).unwrap();
    // The sum of all digests is the last thing in the row of the session.
    let all = "SELECT content,digest FROM knotrail_session";
    let (mut session, _): (Vec<u8>, Vec<u8>) = db.query_row(all, [], columns).unwrap();
    let at = session.len() - 32;
    let changed = words(&before).zip(words(&now));
    let sum: Vec<u8> = words(&session[at..])
        .zip(changed)
        .flat_map(|(sum, (old, new))| sum.wrapping_sub(old).wrapping_add(new).to_le_bytes())
        .collect();
    session[at..].copy_from_slice(&sum);
    let mut covered = b"knotrail.session.4".to_vec();
    covered.extend(5u64.to_le_bytes());
    covered.extend(b"pupil");
    covered.extend(&session);
    let change = "UPDATE knotrail_session SET content=?1,digest=?2";
    db.execute(change, params![session, pin(&covered)]).unwrap();
    match remake(&read(&mut db), &mut store) {
        Err(Unmade::OtherCommit {
            tick, logged, made, ..
        }) => {
            assert_eq!((tick, logged), (1, [9; 32]));
            assert_eq!(Some(made), e.session().revision_at(1));
        }
        other => panic!("{:?}", other.map(|_| "made")),
    }
}
/// A row of a tick is whole and says that the tick ran on another commit, because
/// it is from an earlier save or somebody made it up. It is derived, so it counts as
/// missing and refuses nothing.
#[test]
fn a_row_of_a_tick_from_an_earlier_save_counts_as_missing() {
    let dir = Dir::new("rows");
    let mut db = dir.connect();
    within(&mut db, create).unwrap();
    let (mut store, mut e) = begin();
    for value in [1.0, 0.75, 0.375] {
        observe(&mut store, &mut e, value);
    }
    put(&mut db, &mut e);
    let one = "SELECT content,digest FROM knotrail_tick WHERE tick=1";
    let row = |db: &Connection| -> (Vec<u8>, Vec<u8>) {
        let columns = |r: &rusqlite::Row<'_>| Ok((r.get(0)?, r.get(1)?));
        db.query_row(one, [], columns).unwrap()
    };
    let older = row(&db);
    let other = build(&mut store, &[], &base(0.5));
    e.rebase(&mut store, other).unwrap();
    put(&mut db, &mut e);
    let is = row(&db);
    assert_ne!(older.0[..32], is.0[..32]);
    e.settle(&store).unwrap();

    let mut made_up = is.0.clone();
    made_up[..32].fill(9);
    let mut covered = b"knotrail.tick.4".to_vec();
    covered.extend(read(&mut db).entries()[0].digest());
    covered.extend(1u64.to_le_bytes());
    covered.extend(&made_up);
    let made_up = (made_up, pin(&covered).to_vec());
    let damaged = (older.0.clone(), vec![0; 32]);
    for (content, digest) in [older, made_up, damaged, is] {
        let change = "UPDATE knotrail_tick SET content=?1,digest=?2 WHERE tick=1";
        db.execute(change, params![content, digest]).unwrap();
        let mut made = remake(&read(&mut db), &mut store).unwrap();
        made.settle(&store).unwrap();
        assert!(seen(made.session()) == seen(e.session()));
    }
    db.execute("DELETE FROM knotrail_tick WHERE tick=1", [])
        .unwrap();
    remake(&read(&mut db), &mut store).unwrap();
}
/// One that counts loses its row while the session runs. The later ones go on
/// building on it and count too, but nobody can go on from them.
#[test]
fn a_checkpoint_that_counts_and_has_no_row_is_reported() {
    let dir = Dir::new("reported");
    let mut db = dir.connect();
    within(&mut db, create).unwrap();
    let (mut store, mut e) = begin();
    let mut marks = vec![];
    let mut add = |db: &mut Connection, is_whole: bool| {
        observe(&mut store, &mut e, 0.5);
        put(db, &mut e);
        if is_whole {
            let checkpoint = e.whole_checkpoint(&store, &Bits).unwrap();
            let saved = within(db, |tx| {
                let saved = save(tx, &LINEAGE, "pupil", &Bits, e.session(), None)?;
                keep(tx, &LINEAGE, "pupil", &checkpoint)?;
                Ok(saved)
            });
            e.hand_over(saved.unwrap()).unwrap();
        } else {
            mark(db, &store, &mut e);
        }
        let log = read(db);
        let entry = log.entries().len() as u64 - 1;
        let (ops, budget) = (Pupil::default(), Budget::UNLIMITED);
        let receipt = log.verify_evolution(entry, ops, &Bits, &mut store, LIMITS, budget);
        assert_eq!(e.admit(&receipt.unwrap()), Ok(true));
        put(db, &mut e);
        marks.push(entry);
        entry
    };
    let serving = |db: &mut Connection| {
        let audited = within(db, |tx| audit(tx, &LINEAGE, "pupil")).unwrap();
        // Whoever only loads the log can see the same.
        assert_eq!(read(db).serving(None).unwrap(), audited);
        (audited.goes_on_from, audited.lost, audited.stranded)
    };
    let first = add(&mut db, false);
    let second = add(&mut db, false);
    let third = add(&mut db, false);
    assert_eq!(serving(&mut db), (Some(third), vec![], vec![]));
    // A damaged row is as good as none.
    let flip = "UPDATE knotrail_checkpoint SET content=zeroblob(9) WHERE number=?1";
    let gone = "DELETE FROM knotrail_checkpoint WHERE number=?1";
    for sql in [flip, gone] {
        assert_eq!(db.execute(sql, [second as i64]).unwrap(), 1);
        assert_eq!(serving(&mut db), (Some(first), vec![second], vec![third]));
    }
    // The running session does not know of it, and a whole one ends it.
    let fourth = add(&mut db, false);
    let stranded = vec![third, fourth];
    assert_eq!(
        serving(&mut db),
        (Some(first), vec![second], stranded.clone())
    );
    let whole = add(&mut db, true);
    let is = (Some(whole), vec![second], stranded);
    assert_eq!(serving(&mut db), is);
    // One that nobody verified serves nobody, with its row or without it.
    mark(&mut db, &store, &mut e);
    let unverified = read(&mut db).entries().len() as i64 - 1;
    assert_eq!(serving(&mut db), is);
    assert_eq!(db.execute(gone, [unverified]).unwrap(), 1);
    assert_eq!(serving(&mut db), is);
}
/// SQLite walks through a long value to reach what stands behind it.
#[test]
fn nothing_stands_behind_a_column_that_can_be_long() {
    let dir = Dir::new("columns");
    let mut db = dir.connect();
    within(&mut db, create).unwrap();
    for (table, long) in [
        ("knotrail_session", "content"),
        ("knotrail_log", "entry"),
        ("knotrail_tick", "content"),
        ("knotrail_checkpoint", "content"),
        ("knotrail_result", "value"),
    ] {
        let last = "SELECT name FROM pragma_table_info(?1) ORDER BY cid DESC LIMIT 1";
        let last: String = db.query_row(last, [table], |r| r.get(0)).unwrap();
        assert_eq!(last, long, "{table}");
    }
}
