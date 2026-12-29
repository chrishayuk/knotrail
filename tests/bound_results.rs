#![cfg(all(feature = "compute", feature = "sqlite"))]
//! What a saved result is bound to. One row of the results is changed so that more and more of
//! it agrees, and the session is opened by its rows or by the causes alone. A save never makes
//! the audit accept a result that nobody computed.
#[path = "saved/desk.rs"]
mod desk;
#[allow(dead_code)]
mod saved;
#[path = "saved/scratch.rs"]
mod scratch;

use desk::{Desk, NAME, OTHER, ROOMY};
use knotrail::{
    compute::{Codec, Session},
    pin, Pin,
};
use rusqlite::params;
use saved::{observed, Bytes, Sums, LIMITS, NODES};

/// As the engine seals a result.
fn sealed(cause: &Pin, kind: i64, identity: &Pin, value: &[u8]) -> Pin {
    let kind = kind.to_le_bytes();
    let version = Bytes.version();
    let parts: [&[u8]; 6] = [
        b"knotrail.result.4",
        &version,
        cause,
        &kind,
        identity,
        value,
    ];
    pin(&parts.concat())
}
#[derive(Clone, Copy, Debug, PartialEq)]
enum Change {
    /// The bytes of the other result, and nothing else.
    Value,
    /// Everything of the other result but its cause.
    Row,
    /// The bytes of the other result, sealed again under the cause and identity that stood here.
    Resealed,
    /// The bytes and the identity of the other result, sealed again under this cause. Whole in
    /// itself: what an operation would leave that once gave another answer to the same question.
    Whole,
}
/// What is lost besides.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Lost {
    Nothing,
    /// The rows that say where each result holds.
    Rows,
    /// The count of the results.
    Count,
    /// Both, and the counts of all sessions.
    All,
}
impl Lost {
    fn sql(self) -> &'static str {
        match self {
            Self::Nothing => "",
            Self::Rows => "DELETE FROM knotrail_placed",
            Self::Count => "DELETE FROM knotrail_derived WHERE session=0",
            Self::All => "DELETE FROM knotrail_placed; DELETE FROM knotrail_derived",
        }
    }
}
struct Stored {
    number: i64,
    cause: Pin,
    kind: i64,
    identity: Pin,
    digest: Pin,
    value: Vec<u8>,
}
fn stored(desk: &Desk, node: u64, tick: u64) -> Stored {
    let find = "SELECT r.number,r.cause,r.kind,r.identity,r.digest,r.value FROM knotrail_placed p
         JOIN knotrail_result r ON r.number=p.result
         WHERE p.node=?1 AND p.first<=?2 AND p.until>?2";
    let columns = |r: &rusqlite::Row<'_>| {
        Ok(Stored {
            number: r.get(0)?,
            cause: r.get(1)?,
            kind: r.get(2)?,
            identity: r.get(3)?,
            digest: r.get(4)?,
            value: r.get(5)?,
        })
    };
    let place = [node as i64, tick as i64];
    desk.db().query_row(find, place, columns).unwrap()
}
/// The place whose result is changed.
const NODE: u64 = 3;
const TICK: u64 = 2;
fn change(desk: &Desk, change: Change) {
    let (is, old) = (stored(desk, NODE, TICK), stored(desk, NODE, 0));
    assert_eq!(
        is.digest,
        sealed(&is.cause, is.kind, &is.identity, &is.value)
    );
    assert_ne!(old.value, is.value);
    let (identity, digest) = match change {
        Change::Value => (is.identity, is.digest),
        Change::Row => (old.identity, old.digest),
        Change::Resealed => (
            is.identity,
            sealed(&is.cause, is.kind, &is.identity, &old.value),
        ),
        Change::Whole => (
            old.identity,
            sealed(&is.cause, is.kind, &old.identity, &old.value),
        ),
    };
    let set = "UPDATE knotrail_result SET value=?2,identity=?3,digest=?4 WHERE number=?1";
    let row = params![is.number, old.value, identity, digest];
    assert_eq!(desk.db().execute(set, row).unwrap(), 1);
}
fn is_same(one: &Session<Sums>, other: &Session<Sums>) -> bool {
    let mut places = (0..other.ticks()).flat_map(|tick| (1..=NODES).map(move |id| (tick, id)));
    places.all(|(tick, id)| one.value(tick, id) == other.value(tick, id))
}
#[test]
fn no_save_makes_a_result_count_that_nobody_computed() {
    for changed in [Change::Value, Change::Row, Change::Resealed, Change::Whole] {
        for lost in [Lost::Nothing, Lost::Rows, Lost::Count, Lost::All] {
            let case = format!("{changed:?}, lost {lost:?}");
            let mut desk = Desk::new();
            let sessions = desk.sessions(ROOMY);
            let mut s = observed(&desk.graph(), [1, 2, 3, 4]);
            sessions.save(&mut desk.repo, NAME, &mut s).unwrap();
            change(&desk, changed);
            desk.db().execute_batch(lost.sql()).unwrap();
            assert!(desk.audit().is_err(), "{case}");

            let sessions = desk.sessions(ROOMY);
            let mut again = desk.open(&sessions, LIMITS);
            again.settle(&desk.graph()).unwrap();
            // Without the count of the results none is taken. With it, one that is whole in
            // itself passes until somebody compares, which an audit does.
            let can_pass = changed == Change::Whole && matches!(lost, Lost::Nothing | Lost::Rows);
            assert_eq!(is_same(&again, &s), !can_pass, "{case}");

            sessions.save(&mut desk.repo, NAME, &mut again).unwrap();
            let sessions = desk.sessions(ROOMY);
            let mut last = desk.open(&sessions, LIMITS);
            last.settle(&desk.graph()).unwrap();
            let is_right = is_same(&last, &s);
            assert!(
                is_right || desk.audit().is_err(),
                "{case}: the audit accepts it"
            );
            assert!(
                is_right || lost == Lost::Nothing,
                "{case}: it is still served"
            );

            // The one that had taken it gave it up, and does not bring it back.
            if lost != Lost::Nothing {
                again.settle(&desk.graph()).unwrap();
                assert!(is_same(&again, &s), "{case}: it is kept");
                again.observe(&desk.graph(), [(1, 5)]).unwrap();
                sessions.save(&mut desk.repo, NAME, &mut again).unwrap();
                let sessions = desk.sessions(ROOMY);
                let mut last = desk.open(&sessions, LIMITS);
                last.settle(&desk.graph()).unwrap();
                assert!(is_same(&last, &again), "{case}");
                desk.audit().unwrap();
            }
        }
    }
}
/// A session takes a result while the count is there, and then the count is lost. By then
/// nobody can say whether what it holds was counted.
#[test]
fn what_was_taken_before_the_count_was_lost_is_not_shared() {
    for lost in [Lost::Count, Lost::All] {
        let mut desk = Desk::new();
        let sessions = desk.sessions(ROOMY);
        let mut s = observed(&desk.graph(), [1, 2, 3, 4]);
        sessions.save(&mut desk.repo, NAME, &mut s).unwrap();
        change(&desk, Change::Whole);
        let sessions = desk.sessions(ROOMY);
        let mut again = desk.open(&sessions, LIMITS);
        again.settle(&desk.graph()).unwrap();
        assert!(!is_same(&again, &s));

        desk.db().execute_batch(lost.sql()).unwrap();
        for one in [&mut again, &mut s] {
            one.observe(&desk.graph(), [(1, 5)]).unwrap();
        }
        sessions.save(&mut desk.repo, NAME, &mut again).unwrap();
        again.settle(&desk.graph()).unwrap();
        assert!(is_same(&again, &s), "{lost:?}: it is kept");
        let sessions = desk.sessions(ROOMY);
        let mut last = desk.open(&sessions, LIMITS);
        last.settle(&desk.graph()).unwrap();
        assert!(is_same(&last, &s), "{lost:?}: it is shared");
    }
}
/// Two sessions took the same result, and its count is lost. The first one to save drops all
/// and counts anew. The other one then finds a good count, and has to see that it is another
/// than that of the results that it took.
#[test]
fn a_new_count_does_not_vouch_for_what_another_session_took_before() {
    for lost in [Lost::Count, Lost::All] {
        for saves in 1..=3 {
            let case = format!("{lost:?} {saves}");
            let mut desk = Desk::new();
            let sessions = desk.sessions(ROOMY);
            let mut s = observed(&desk.graph(), [1, 2, 3, 4]);
            sessions.save(&mut desk.repo, NAME, &mut s).unwrap();
            let mut t = observed(&desk.graph(), [1, 2, 3, 4]);
            sessions.save(&mut desk.repo, OTHER, &mut t).unwrap();
            change(&desk, Change::Whole);

            let sessions = desk.sessions(ROOMY);
            let mut one = desk.open(&sessions, LIMITS);
            let other = sessions.open(&desk.repo, OTHER, Sums, &desk.store, LIMITS);
            let mut other = other.unwrap().unwrap();
            for session in [&mut one, &mut other] {
                session.settle(&desk.graph()).unwrap();
                assert!(!is_same(session, &s), "{case}");
            }
            desk.db().execute_batch(lost.sql()).unwrap();
            for value in 0..saves {
                for session in [&mut one, &mut other, &mut s] {
                    session.observe(&desk.graph(), [(1, 5 + value)]).unwrap();
                }
                sessions.save(&mut desk.repo, NAME, &mut one).unwrap();
            }
            sessions.save(&mut desk.repo, OTHER, &mut other).unwrap();
            for session in [&mut one, &mut other] {
                session.settle(&desk.graph()).unwrap();
                assert!(is_same(session, &s), "{case}: it is kept");
            }
            for name in [NAME, OTHER] {
                let sessions = desk.sessions(ROOMY);
                let last = sessions.open(&desk.repo, name, Sums, &desk.store, LIMITS);
                let mut last = last.unwrap().unwrap();
                last.settle(&desk.graph()).unwrap();
                assert!(is_same(&last, &s), "{case}: {name} is served it");
            }
            desk.audit().unwrap();
        }
    }
}
/// Somebody does not trust the results and has all of them forgotten, while a session goes on
/// that took a wrong one. It gives that up and does not bring it back.
#[test]
fn what_was_forgotten_on_purpose_does_not_come_back() {
    for times in 1..=2 {
        let mut desk = Desk::new();
        let sessions = desk.sessions(ROOMY);
        let mut s = observed(&desk.graph(), [1, 2, 3, 4]);
        sessions.save(&mut desk.repo, NAME, &mut s).unwrap();
        change(&desk, Change::Whole);
        let sessions = desk.sessions(ROOMY);
        let mut again = desk.open(&sessions, LIMITS);
        again.settle(&desk.graph()).unwrap();
        assert!(!is_same(&again, &s));

        for _ in 0..times {
            sessions.forget_results(&mut desk.repo).unwrap();
        }
        sessions.save(&mut desk.repo, NAME, &mut again).unwrap();
        again.settle(&desk.graph()).unwrap();
        assert!(is_same(&again, &s), "it is kept");
        sessions.save(&mut desk.repo, NAME, &mut again).unwrap();
        let sessions = desk.sessions(ROOMY);
        let mut last = desk.open(&sessions, LIMITS);
        last.settle(&desk.graph()).unwrap();
        assert_eq!(last.spent().physical.operations, 0, "nothing is shared");
        assert!(is_same(&last, &s), "it is shared");
        desk.audit().unwrap();
    }
}
/// **Only results are given up.** What was observed and replaced, the log and the checkpoints
/// that count stay as they were, in the session and in the file.
#[test]
fn evidence_and_checkpoints_are_never_given_up() {
    let mut desk = Desk::new();
    let sessions = desk.sessions(ROOMY);
    let mut s = observed(&desk.graph(), [1, 2, 3, 4]);
    s.intervene(&desk.graph(), 1, NODE, Some(50)).unwrap();
    sessions.save(&mut desk.repo, NAME, &mut s).unwrap();
    let checkpoint = s.checkpoint(&desk.graph(), &Bytes).unwrap();
    let marked = sessions.save_checkpoint(&mut desk.repo, NAME, &mut s, &checkpoint);
    marked.unwrap();
    let log = sessions.log(&desk.repo, NAME).unwrap().unwrap();
    let entry = log.entries().last().unwrap().number();
    let free = knotrail::compute::Budget::UNLIMITED;
    let receipt = log.verify_session(entry, Sums, &Bytes, &desk.store, LIMITS, free);
    assert_eq!(s.admit(&receipt.unwrap()), Ok(true));
    sessions.save(&mut desk.repo, NAME, &mut s).unwrap();

    let mut again = desk.open(&sessions, LIMITS);
    again.settle(&desk.graph()).unwrap();
    let evidence = |session: &Session<Sums>| {
        let all = (1..=NODES).flat_map(|node| session.observed(node).map(move |one| (node, one)));
        format!("{:?}", all.collect::<Vec<_>>())
    };
    let (was, stood) = (evidence(&again), again.checkpoints().to_vec());
    assert!(stood[0].has_authority());
    let entries = |desk: &Desk| {
        let log = sessions.log(&desk.repo, NAME).unwrap().unwrap();
        assert!(log.standings().unwrap()[0].has_authority());
        log.entries()
            .iter()
            .map(|entry| entry.digest())
            .collect::<Vec<_>>()
    };
    let logged = entries(&desk);

    sessions.forget_results(&mut desk.repo).unwrap();
    sessions.save(&mut desk.repo, NAME, &mut again).unwrap();
    assert!(!is_same(&again, &s), "nothing was given up");
    assert_eq!(evidence(&again), was);
    assert_eq!(again.checkpoints(), stood);
    assert_eq!(entries(&desk), logged);
    again.settle(&desk.graph()).unwrap();
    assert!(is_same(&again, &s));
    assert_eq!(again.value(1, NODE), Some(&50));
}
/// Whoever computed everything itself keeps and shares it, although the count was lost.
#[test]
fn what_nobody_took_stays_and_is_shared() {
    for lost in [Lost::Count, Lost::All] {
        let mut desk = Desk::new();
        let sessions = desk.sessions(ROOMY);
        let mut s = observed(&desk.graph(), [1, 2, 3, 4]);
        sessions.save(&mut desk.repo, NAME, &mut s).unwrap();
        desk.db().execute_batch(lost.sql()).unwrap();
        s.observe(&desk.graph(), [(1, 5)]).unwrap();
        sessions.save(&mut desk.repo, NAME, &mut s).unwrap();
        s.settle(&desk.graph()).unwrap();
        assert_eq!(s.spent().physical.operations, 0, "{lost:?}");
        let sessions = desk.sessions(ROOMY);
        let mut again = desk.open(&sessions, LIMITS);
        again.settle(&desk.graph()).unwrap();
        assert_eq!(again.spent().physical.operations, 0, "{lost:?}");
        assert!(is_same(&again, &s));
        desk.audit().unwrap();
    }
}
/// The count is there and right, so nothing goes: neither by opening nor by a save.
#[test]
fn a_whole_file_keeps_its_results() {
    let mut desk = Desk::new();
    let sessions = desk.sessions(ROOMY);
    let mut s = observed(&desk.graph(), [1, 2, 3, 4]);
    sessions.save(&mut desk.repo, NAME, &mut s).unwrap();
    for value in 5..8 {
        let sessions = desk.sessions(ROOMY);
        let mut again = desk.open(&sessions, LIMITS);
        again.settle(&desk.graph()).unwrap();
        assert_eq!(again.spent().physical.operations, 0);
        for one in [&mut again, &mut s] {
            one.observe(&desk.graph(), [(1, value)]).unwrap();
        }
        assert_eq!(again.spent().logical, s.spent().logical);
        sessions.save(&mut desk.repo, NAME, &mut again).unwrap();
        desk.audit().unwrap();
    }
}
