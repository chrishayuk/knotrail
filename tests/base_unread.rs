#![cfg(all(feature = "compute", feature = "sqlite"))]
//! What is said of the graph that a session was given if a part of what is asked is missing,
//! damaged or too much. **It never looks like no known issue.** See `base_warnings.rs`.
#[allow(dead_code)]
mod based;
#[allow(dead_code)]
mod learning;
#[allow(dead_code)]
mod logged;
#[path = "saved/scratch.rs"]
mod scratch;

use based::*;
use knotrail::{compute::*, ordered2::*, Pin};
use logged::{Pupil, PROMPT};
use rusqlite::Connection;

const NONE: BaseTrust = BaseTrust::NoKnownIssue;
const UNREAD: BaseTrust = BaseTrust::NotKnown(Unsure::Unread);

fn asked(desk: &Desk, session: &Session<Pupil>, commits: usize) -> BaseTrust {
    let sessions = &desk.sessions;
    sessions.base_trust(&desk.repo, session, commits).unwrap()
}
fn commits(evolution: &Evolution<Pupil>) -> Vec<Pin> {
    let session = evolution.session();
    let ticks = 0..session.ticks();
    ticks
        .map(|tick| session.revision_at(tick).unwrap())
        .collect()
}
/// Damage every place in the graphs that names this commit, one after another, and give what
/// is said of a session whenever it can still be opened.
fn without(desk: &mut Desk, pin: Pin, name: &str) -> Vec<BaseTrust> {
    let db = Connection::open(desk.file()).unwrap();
    let parts: Vec<(i64, Vec<u8>)> = {
        let mut all = db.prepare("SELECT part,data FROM knotrail_part").unwrap();
        let all = all.query_map([], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
        all.map(Result::unwrap).collect()
    };
    let mut said = vec![];
    for (part, data) in &parts {
        for at in 0..data.len().saturating_sub(31) {
            if data[at..at + 32] != pin {
                continue;
            }
            let set = |data: &[u8]| {
                let set = "UPDATE knotrail_part SET data=?2 WHERE part=?1";
                db.execute(set, rusqlite::params![part, data]).unwrap();
            };
            let mut harmed = data.clone();
            harmed[at] ^= 1;
            set(&harmed);
            if let Ok(store) = desk.repo.load(Verify::OnRead) {
                let sessions = desk.sessions.clone();
                let opened = sessions.open(&desk.repo, name, pupil(0), &store, learning::LIMITS);
                if let Ok(Some(opened)) = opened {
                    assert_eq!(asked(desk, &opened, ROOMY), opened.base_trust());
                    said.push(opened.base_trust());
                }
            }
            set(data);
        }
    }
    assert!(!said.is_empty(), "nothing was damaged");
    said
}
/// One commit in the history of the base is damaged, and what is behind it with it.
#[test]
fn a_history_that_cannot_be_read_is_not_known() {
    let mut desk = Desk::new();
    desk.repo.branch("side", "base").unwrap();
    let mut chain = vec![desk.first];
    for id in 50..53 {
        let put = [Edit::PutNode(id, learning::body("Sum", 0.0))];
        let next = commit(&desk.store, &chain[chain.len() - 1..], &put).unwrap();
        desk.repo.publish("side", &next, &[]).unwrap();
        desk.reload();
        chain.push(next.pin());
    }
    desk.read_on("side", chain[3]);
    desk.refute(FINDER);
    assert_eq!(desk.reader("side").base_trust(), NONE);
    for said in without(&mut desk, chain[1], "side") {
        assert_eq!(said, UNREAD);
    }
    assert_eq!(desk.reader("side").base_trust(), NONE);
}
/// What an evolution learned leads back to the base of the session, and one commit on the way
/// is damaged. What is behind that could be the base itself.
#[test]
fn a_learned_chain_that_cannot_be_read_is_not_known() {
    let mut desk = Desk::new();
    let mut misled = desk.learned(WRONG, &VALUES);
    misled
        .intervene(&mut desk.store, 0, PROMPT, Some(0.75))
        .unwrap();
    desk.save(MISLED, &mut misled);
    let middle = commits(&misled)[2];
    assert!(middle != desk.first && middle != misled.session().revision());
    desk.read_on(READER, desk.first);
    desk.refute(FINDER);
    assert_eq!(desk.reader(READER).base_trust(), NONE);
    for said in without(&mut desk, middle, READER) {
        assert_eq!(said, UNREAD);
    }
}
/// The history of the base is one commit and the logs are short, but what was learned on it
/// is more than the limit.
#[test]
fn a_learned_chain_that_is_too_long_is_not_known() {
    let mut desk = Desk::new();
    desk.mislead();
    desk.read_on(READER, desk.first);
    desk.refute(FINDER);
    desk.cure(MISLED);
    let reader = desk.reader(READER);
    let limit = BaseTrust::NotKnown(Unsure::Limit);
    for commits in 1..=VALUES.len() {
        assert_eq!(asked(&desk, &reader, commits), limit, "{commits}");
    }
    assert_eq!(asked(&desk, &reader, ROOMY), NONE);
}
/// The old graph counts as wrong only if all that was learned in its place is known. It could
/// be the same.
#[test]
fn a_replacement_that_is_partly_known_confirms_nothing() {
    let mut desk = Desk::new();
    let tip = desk.mislead();
    desk.read_on(READER, tip);
    desk.refute(FINDER);
    let old = desk.evolution(MISLED);
    let right = commits(&desk.cure(MISLED))[2];
    assert!(right != desk.first && !commits(&old).contains(&right));
    assert!(matches!(
        desk.reader(READER).base_trust(),
        BaseTrust::Wrong(_)
    ));
    for said in without(&mut desk, right, READER) {
        assert!(matches!(said, BaseTrust::Affected(_)), "{said}");
    }
}
/// The row of a session is damaged and the list of refutations is lost.
#[test]
fn refutations_that_are_not_known_are_not_none() {
    let mut desk = Desk::new();
    let tip = desk.mislead();
    desk.read_on(READER, tip);
    desk.refute(FINDER);
    let mut reader = desk.reader(READER);
    let db = Connection::open(desk.file()).unwrap();
    db.execute_batch(
        "DROP TABLE knotrail_doubt;
         UPDATE knotrail_session SET digest=zeroblob(32) WHERE name='finder'",
    )
    .unwrap();
    let unknown = BaseTrust::NotKnown(Unsure::Refutations);
    assert_eq!(asked(&desk, &reader, ROOMY), unknown);
    let first = Graph::open(&desk.store, desk.first).unwrap();
    reader.revise(&first).unwrap();
    assert_eq!(reader.base_trust(), unknown);
    // The list of the sessions is damaged with it, so the audit refuses the file.
    let all = Repository::check_bases(&desk.file(), ROOMY);
    assert!(matches!(all, Err(Failure::Damaged(Damage::Sessions))));
}
/// Not even the list of the sessions can be read while a session moves.
#[test]
fn a_look_that_fails_is_not_known() {
    let mut desk = Desk::new();
    let tip = desk.mislead();
    desk.read_on(READER, tip);
    desk.refute(FINDER);
    let mut reader = desk.reader(READER);
    let db = Connection::open(desk.file()).unwrap();
    let first = Graph::open(&desk.store, desk.first).unwrap();
    // First while the list of refutations is there, and then the look cannot even begin.
    for harm in [
        "ALTER TABLE knotrail_session RENAME TO gone",
        "DROP TABLE knotrail_doubt",
    ] {
        db.execute_batch(harm).unwrap();
        reader.revise(&first).unwrap();
        assert_eq!(reader.base_trust(), UNREAD, "{harm}");
        assert_eq!(asked(&desk, &reader, ROOMY), UNREAD, "{harm}");
    }
}
/// v0.9.0 goes on with an evolution that had learned again, and leaves the table of
/// refutations as it was. So nothing says any more that the evolution is right.
#[test]
fn an_earlier_version_that_goes_on_ends_the_confirmation() {
    let mut desk = Desk::new();
    let tip = desk.mislead();
    desk.read_on(READER, tip);
    desk.refute(FINDER);
    let mut cured = desk.cure(MISLED);
    let is_wrong = |trust: &BaseTrust| matches!(trust, BaseTrust::Wrong(_));
    assert!(is_wrong(&desk.reader(READER).base_trust()));
    let db = Connection::open(desk.file()).unwrap();
    db.execute_batch("CREATE TEMP TABLE before AS SELECT * FROM knotrail_doubt")
        .unwrap();
    observe(&mut desk, &mut cured, 0.75);
    desk.save(MISLED, &mut cured);
    assert!(is_wrong(&desk.reader(READER).base_trust()));
    db.execute_batch(
        "DELETE FROM knotrail_doubt; INSERT INTO knotrail_doubt SELECT * FROM temp.before",
    )
    .unwrap();
    desk.reload();
    assert_eq!(desk.evolution(MISLED).trust(), Trust::Doubtful);
    let said = desk.reader(READER).base_trust();
    assert!(matches!(said, BaseTrust::Affected(_)), "{said}");
    assert_eq!(desk.audited(READER), Some(said));
}
