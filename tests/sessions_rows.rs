#![cfg(all(feature = "compute", feature = "sqlite"))]
//! What a session does when rows are old or damaged, when somebody else is faster, and
//! when a later version wrote them.
#[path = "saved/desk.rs"]
mod desk;
#[allow(dead_code)]
mod saved;
#[path = "saved/scratch.rs"]
mod scratch;
#[path = "stored/seal.rs"]
mod seal;

use desk::{wider, Desk, NAME, OTHER, ROOMY};
use knotrail::{
    compute::{
        tables::{self, Failed},
        Evaluation, Evolution, Options, Refusal, Unopened, Unread,
    },
    ordered2::{Damage, Durability, Failure, Graph, Repository, Verify},
    pin, Pin,
};
use rusqlite::TransactionBehavior;
use saved::{live, observed, Bytes, Sums, LIMITS};
use std::{
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc,
    },
    thread,
    time::Duration,
};

/// The commits of a session are in its log. Those of an evolution are only in the
/// rows of its ticks, so nothing is dropped unless these can be trusted.
#[test]
fn compaction_drops_nothing_because_of_a_wrong_row() {
    let whole = "content=(SELECT content FROM knotrail_tick t WHERE t.tick=1 AND t.session=";
    for damage in [
        "DELETE FROM knotrail_tick WHERE tick=2".to_string(),
        "UPDATE knotrail_tick SET content=zeroblob(48) WHERE tick=2".into(),
        "UPDATE knotrail_tick SET content=zeroblob(9) WHERE tick=2".into(),
        // That of another tick.
        format!("UPDATE knotrail_tick SET {whole}knotrail_tick.session) WHERE tick=2"),
        // As it was before the last save, with a right digest.
        "UPDATE knotrail_tick SET content=k.content,digest=k.digest
         FROM kept k WHERE k.session=knotrail_tick.session AND k.tick=knotrail_tick.tick"
            .into(),
    ] {
        let mut desk = Desk::new();
        let sessions = desk.sessions(ROOMY);
        let next = wider(&desk.store, desk.tip);
        desk.repo.branch_at("main", desk.tip, &desk.store).unwrap();
        desk.repo.publish("main", &next, &[]).unwrap();
        let to = next.admit(&mut desk.store).unwrap();
        let mut s = observed(&desk.graph(), [1, 2, 3]);
        let mut e = Evolution::new(Sums, &desk.graph(), LIMITS).unwrap();
        for value in [1, 2, 3] {
            e.observe(&mut desk.store, [(1, value)]).unwrap();
        }
        let save = |desk: &mut Desk, s: &mut _, e: &mut _| {
            sessions.save(&mut desk.repo, NAME, s).unwrap();
            sessions.save_evolution(&mut desk.repo, OTHER, e).unwrap();
        };
        save(&mut desk, &mut s, &mut e);
        desk.run("CREATE TABLE kept AS SELECT * FROM knotrail_tick");
        let moved = Graph::open(&desk.store, to).unwrap();
        s.revise_from(&moved, 1, None).unwrap();
        e.intervene(&mut desk.store, 1, 2, Some(7)).unwrap();
        save(&mut desk, &mut s, &mut e);
        assert!(desk.run(&damage) >= 2);

        let store = desk.repo.load(Verify::Now).unwrap();
        let before = desk.repo.commits("main").unwrap();
        let refused = desk.repo.compact(&store, &[], 1 << 20);
        let Err(Failure::Unnamed { session, .. }) = refused else {
            panic!("{damage}: {refused:?}");
        };
        assert_eq!(session, OTHER, "{damage}");
        assert_eq!(desk.repo.commits("main").unwrap(), before);
        // Whoever opens and saves it makes the rows again.
        let mut store = desk.repo.load(Verify::Now).unwrap();
        let again = sessions.open_evolution(&desk.repo, OTHER, Sums, &mut store, LIMITS);
        let mut again = again.unwrap().unwrap();
        sessions
            .save_evolution(&mut desk.repo, OTHER, &mut again)
            .unwrap();
        desk.audit_of(OTHER).unwrap();
        desk.repo.compact(&store, &[], 1 << 20).unwrap();
        let mut fresh = desk.repo.load(Verify::Now).unwrap();
        let one = sessions.open(&desk.repo, NAME, Sums, &fresh, LIMITS);
        assert_eq!(live(&one.unwrap().unwrap()), live(&s), "{damage}");
        let other = sessions.open_evolution(&desk.repo, OTHER, Sums, &mut fresh, LIMITS);
        let mut other = other.unwrap().unwrap();
        other.settle(&fresh).unwrap();
        e.settle(&desk.store).unwrap();
        assert_eq!(live(other.session()), live(e.session()), "{damage}");
    }
}

/// Whoever is asked to stop at any moment gets that answer and nothing else.
#[test]
fn opening_can_be_stopped_before_anything_is_read() {
    let mut desk = Desk::new();
    let sessions = desk.sessions(ROOMY);
    let mut s = observed(&desk.graph(), [1; 20]);
    sessions.save(&mut desk.repo, NAME, &mut s).unwrap();
    let rows = desk.count("SELECT count(*) FROM knotrail_placed") as u64;
    let asked = Arc::new(AtomicU64::new(0));
    let open = |desk: &Desk, most: u64| {
        let count = asked.clone();
        count.store(0, Ordering::Relaxed);
        let mut options = LIMITS;
        options.budget.stop = Some(Arc::new(move || {
            count.fetch_add(1, Ordering::Relaxed) >= most
        }));
        let opened = sessions.open(&desk.repo, NAME, Sums, &desk.store, options);
        (opened.map(|_| ()), asked.load(Ordering::Relaxed))
    };
    let (opened, all) = open(&desk, u64::MAX);
    opened.unwrap();
    // Each tick, each entry and each row of a result.
    assert!(all > 20 + 21 + rows, "{all} {rows}");
    for most in 0..all {
        let (opened, asked) = open(&desk, most);
        let is_stopped = matches!(opened, Err(Unopened::Refused(Refusal::Stopped)));
        assert!(
            is_stopped && asked == most + 1,
            "{most} of {all}: {opened:?}"
        );
    }
    // It was not even looked at.
    desk.run("UPDATE knotrail_session SET digest=zeroblob(32)");
    let (opened, _) = open(&desk, 0);
    assert!(matches!(opened, Err(Unopened::Refused(Refusal::Stopped))));
}

/// Somebody else moves the session to a branch while a save waits for its turn. That
/// save names no branch, so it leaves this one.
#[test]
fn a_save_without_a_branch_keeps_the_one_that_is_there_when_it_writes() {
    let mut desk = Desk::new();
    let sessions = desk.sessions(ROOMY);
    let mut s = observed(&desk.graph(), [1, 2]);
    sessions.save(&mut desk.repo, NAME, &mut s).unwrap();
    let lineage = desk.repo.lineage();
    let mut db = desk.db();
    let twin = desk.open(&sessions, LIMITS);
    let tx = db
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .unwrap();
    thread::scope(|scope| {
        let saves = scope.spawn(|| sessions.save(&mut desk.repo, NAME, &mut s));
        // It has read by now whatever it reads before it writes.
        thread::sleep(Duration::from_millis(400));
        _ = tables::save(&tx, &lineage, NAME, &Bytes, &twin, Some("moved")).unwrap();
        tx.commit().unwrap();
        saves.join().unwrap().unwrap();
    });
    let tx = db.transaction().unwrap();
    let row = tables::look(&tx, &lineage, NAME).unwrap().unwrap();
    assert_eq!(row.branch.as_deref(), Some("moved"));
}

/// That says nothing against it.
#[test]
fn a_result_that_cannot_be_read_now_is_not_counted_as_damaged() {
    let mut desk = Desk::new();
    let sessions = desk.sessions(ROOMY);
    let mut s = observed(&desk.graph(), [1, 2]);
    sessions.save(&mut desk.repo, NAME, &mut s).unwrap();
    desk.run("DELETE FROM knotrail_placed");
    let mut again = desk.open(&sessions, LIMITS);
    desk.db()
        .execute_batch("ALTER TABLE knotrail_result RENAME TO away")
        .unwrap();
    again.settle(&desk.graph()).unwrap();
    assert_eq!(live(&again), live(&s));
    assert_eq!(sessions.rejected(), 0);
}

/// A later version can write another format of a session or another kind of entry,
/// and name a feature that whoever reads has to know. This one says which it is, and
/// no compaction drops what such a session needs.
#[test]
fn what_a_later_version_writes_is_refused_by_name() {
    let mut desk = Desk::new();
    let sessions = desk.sessions(ROOMY);
    let mut s = observed(&desk.graph(), [1, 2]);
    sessions.save(&mut desk.repo, NAME, &mut s).unwrap();
    let whole = desk.repo.load(Verify::Now).unwrap();
    let refused = |desk: &mut Desk| {
        let opened = sessions.open(&desk.repo, NAME, Sums, &desk.store, LIMITS);
        let compacted = desk.repo.compact(&whole, &[], 1 << 20);
        assert!(matches!(compacted, Err(Failure::Unnamed { session, .. }) if session == NAME));
        let Err(Unopened::Saved(failed)) = opened.map(|_| ()) else {
            panic!("it was opened");
        };
        failed
    };
    desk.run("UPDATE knotrail_session SET format=5");
    seal::seal(&desk.db());
    let failed = refused(&mut desk);
    assert!(matches!(failed, Failed::Format(5)));
    assert!(failed.to_string().contains("format 5"));
    desk.run("UPDATE knotrail_session SET format=4");
    seal::seal(&desk.db());

    let db = desk.db();
    let read = |r: &rusqlite::Row<'_>| Ok((r.get(0)?, r.get(1)?));
    let entry = "SELECT entry,digest FROM knotrail_log WHERE number=?1";
    let (_, before): (Vec<u8>, Pin) = db.query_row(entry, [1], read).unwrap();
    let (mut bytes, _): (Vec<u8>, Pin) = db.query_row(entry, [2], read).unwrap();
    bytes[8] = 13;
    let digest = pin(&[&b"knotrail.log.4"[..], &before, &bytes].concat());
    let set = "UPDATE knotrail_log SET entry=?1,digest=?2 WHERE number=2";
    db.execute(set, rusqlite::params![bytes, digest]).unwrap();
    let failed = refused(&mut desk);
    let expected = Unread::Unknown { entry: 2, kind: 13 };
    assert!(matches!(&failed, Failed::Unread(unread) if *unread == expected));
    assert!(failed.to_string().contains("kind 13"));

    let feature = "INSERT INTO knotrail_feature(name,version,need) VALUES('spans',1,'read')";
    desk.run(feature);
    seal::seal_meta(&desk.db());
    let opened = Repository::open(&desk.scratch.0.join("graph"), Durability::System);
    let told = opened.map(|_| ()).unwrap_err().to_string();
    assert!(told.contains("spans") && told.contains("read"), "{told}");
}

/// It is whole and from an earlier time. The sum over all of them says so. Without
/// that it names an entry that is no longer the last one.
#[test]
fn an_older_row_of_a_session_is_refused() {
    let mut desk = Desk::new();
    let sessions = desk.sessions(ROOMY);
    let mut s = observed(&desk.graph(), [1, 2]);
    sessions.save(&mut desk.repo, NAME, &mut s).unwrap();
    desk.run("CREATE TABLE kept AS SELECT * FROM knotrail_session");
    s.observe(&desk.graph(), [(1, 3)]).unwrap();
    sessions.save(&mut desk.repo, NAME, &mut s).unwrap();
    desk.run("INSERT OR REPLACE INTO knotrail_session SELECT * FROM kept");
    let refused = sessions.open(&desk.repo, NAME, Sums, &desk.store, LIMITS);
    let Err(Unopened::Saved(Failed::Store(Failure::Damaged(part)))) = refused.map(|_| ()) else {
        panic!("it was opened");
    };
    assert_eq!(part, Damage::Sessions);
    assert!(sessions.save(&mut desk.repo, NAME, &mut s).is_err());
    seal::seal(&desk.db());
    let refused = sessions.open(&desk.repo, NAME, Sums, &desk.store, LIMITS);
    assert!(matches!(refused, Err(Unopened::Saved(Failed::Unread(_)))));
    s.observe(&desk.graph(), [(1, 4)]).unwrap();
    assert!(sessions.save(&mut desk.repo, NAME, &mut s).is_err());
}
/// The rows say what held when they were written. What changed between that and the
/// moment at which the session was told of it is written by the next save.
#[test]
fn what_changes_before_a_save_is_handed_over_is_saved_by_the_next_one() {
    let mut desk = Desk::new();
    let sessions = desk.sessions(ROOMY);
    let mut s = observed(&desk.graph(), [1, 2, 3]);
    sessions.save(&mut desk.repo, NAME, &mut s).unwrap();
    let mut db = desk.db();
    let tx = db.transaction().unwrap();
    let lineage = desk.repo.lineage();
    let saved = tables::save(&tx, &lineage, NAME, &Bytes, &s, None).unwrap();
    tx.commit().unwrap();
    s.intervene(&desk.graph(), 0, 1, Some(9)).unwrap();
    s.hand_over(saved).unwrap();
    sessions.save(&mut desk.repo, NAME, &mut s).unwrap();
    desk.audit().unwrap();
    assert_eq!(live(&desk.open(&sessions, LIMITS)), live(&s));
}
/// Two go on from one save. One of them writes results without telling the log
/// anything new, so the other may still save. It has to see that the rows are not
/// those that it knows.
#[test]
fn rows_that_somebody_else_wrote_since_are_not_relied_on() {
    let mut desk = Desk::new();
    let none = desk.sessions(0);
    let mut first = observed(&desk.graph(), [1, 2, 3]);
    none.save(&mut desk.repo, NAME, &mut first).unwrap();
    let sessions = desk.sessions(ROOMY);
    let on_demand = Options {
        evaluation: Evaluation::OnDemand,
        ..LIMITS
    };
    let mut one = desk.open(&none, LIMITS);
    let mut other = desk.open(&none, on_demand);
    one.settle(&desk.graph()).unwrap();
    sessions.save(&mut desk.repo, NAME, &mut one).unwrap();
    // All of it is in doubt here already, so nothing seems to change.
    other.intervene(&desk.graph(), 0, 1, Some(9)).unwrap();
    sessions.save(&mut desk.repo, NAME, &mut other).unwrap();
    desk.audit().unwrap();
    let mut again = desk.open(&sessions, LIMITS);
    again.settle(&desk.graph()).unwrap();
    first.intervene(&desk.graph(), 0, 1, Some(9)).unwrap();
    assert_eq!(live(&again), live(&first));
}
/// Whoever writes next repairs that, also for a session that is not its own.
#[test]
fn a_session_whose_count_is_lost_is_whole_after_the_save_of_another_one() {
    let mut desk = Desk::new();
    let sessions = desk.sessions(ROOMY);
    let mut one = observed(&desk.graph(), [1, 2]);
    let mut other = observed(&desk.graph(), [3, 4]);
    sessions.save(&mut desk.repo, NAME, &mut one).unwrap();
    sessions.save(&mut desk.repo, OTHER, &mut other).unwrap();
    let audit = |desk: &Desk| {
        let mut db = desk.db();
        let tx = db.transaction().unwrap();
        tables::audit(&tx, &desk.repo.lineage(), OTHER)
    };
    desk.run(
        "UPDATE knotrail_derived SET digest=zeroblob(32)
         WHERE session=(SELECT max(session) FROM knotrail_derived)",
    );
    assert!(matches!(audit(&desk), Err(Failed::Derived)));
    one.observe(&desk.graph(), [(1, 5)]).unwrap();
    sessions.save(&mut desk.repo, NAME, &mut one).unwrap();
    let mut serving = audit(&desk).unwrap();
    // Its rows are gone, and nobody can tell what else had none.
    assert!(std::mem::take(&mut serving.charges_unknown));
    assert_eq!(serving, knotrail::compute::Serving::default());
    // Its own next save knows.
    sessions.save(&mut desk.repo, OTHER, &mut other).unwrap();
    assert!(!audit(&desk).unwrap().charges_unknown);
}
