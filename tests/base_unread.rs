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
/// An evolution that learned from wrong results and was corrected twice before its first save,
/// so the file never gets what the first correction made. **Somebody whom nobody doubts learned
/// so many ticks of that too,** which stands for another copy. Gives what that one has.
fn corrected(ticks: usize) -> (Desk, Pin) {
    let mut desk = Desk::new();
    let mut misled = desk.learned(WRONG, &VALUES);
    let mut learned = vec![];
    for value in [0.75, 1.75] {
        let done = misled.intervene(&mut desk.store, 0, PROMPT, Some(value));
        done.unwrap();
        learned.push((commits(&misled), misled.session().revision()));
    }
    assert!(learned[0].0[2] != learned[1].0[2] && learned[0].1 != learned[1].1);
    desk.save(MISLED, &mut misled);
    desk.reload();
    assert!(Graph::open(&desk.store, learned[0].1).is_err());
    desk.refute(FINDER);
    desk.reload();
    let first = Graph::open(&desk.store, desk.first).unwrap();
    let mut other = Evolution::new(pupil(WRONG), &first, learning::LIMITS).unwrap();
    let sessions = desk.sessions.clone();
    sessions.begin_evolution(&desk.repo, &mut other).unwrap();
    for value in &VALUES[..ticks] {
        observe(&mut desk, &mut other, *value);
    }
    let done = other.intervene(&mut desk.store, 0, PROMPT, Some(0.75));
    done.unwrap();
    desk.save("elsewhere", &mut other);
    let given = learned[0].0.get(ticks).unwrap_or(&learned[0].1);
    assert_eq!(other.session().revision(), *given);
    desk.reload();
    (desk, *given)
}
/// A healthy save leaves out what was corrected again before it. That hinders no answer about
/// the base, and is said only of a graph that can be one of these.
#[test]
fn what_no_save_wrote_hinders_only_whoever_can_rest_on_it() {
    let given_up = BaseTrust::NotKnown(Unsure::GivenUp);
    let (mut desk, middle) = corrected(2);
    let put = |id| [Edit::PutNode(id, learning::body("Sum", 0.0))];
    let on = commit(&desk.store, &[middle], &put(50)).unwrap();
    desk.repo.branch_at("on", middle, &desk.store).unwrap();
    desk.repo.publish("on", &on, &[]).unwrap();
    desk.read_on(READER, desk.first);
    desk.read_on("middle", middle);
    desk.read_on("on", on.pin());
    let said = |desk: &mut Desk, name: &str| {
        let opened = desk.reader(name);
        assert_eq!(asked(desk, &opened, ROOMY), opened.base_trust());
        assert_eq!(desk.audited(name), Some(opened.base_trust()));
        opened.base_trust()
    };
    assert_eq!(said(&mut desk, READER), NONE);
    assert_eq!(desk.evolution(MISLED).session().base_trust(), NONE);
    assert_eq!(said(&mut desk, "middle"), given_up);
    assert_eq!(said(&mut desk, "on"), given_up);
    // What it learns in place of that is fine, also if it is corrected as often.
    let mut cured = desk.cure(MISLED);
    for value in [0.625, 1.25] {
        let done = cured.intervene(&mut desk.store, 0, PROMPT, Some(value));
        done.unwrap();
    }
    desk.save(MISLED, &mut cured);
    desk.read_on("late", cured.session().revision());
    assert_eq!(said(&mut desk, "late"), NONE);
    assert_eq!(said(&mut desk, READER), NONE);
    assert_eq!(said(&mut desk, "middle"), given_up);
    assert_eq!(said(&mut desk, "on"), given_up);
}
/// The log names it, so whoever has it from elsewhere is warned.
#[test]
fn what_was_given_up_and_came_back_is_affected() {
    let (mut desk, gone) = corrected(VALUES.len());
    desk.read_on(READER, gone);
    let said = desk.reader(READER).base_trust();
    assert!(matches!(said, BaseTrust::Affected(_)), "{said}");
}
/// The last correction before a save has to be there, also if more was observed since and
/// corrected behind it. One that was replaced has not.
#[test]
fn what_a_save_wrote_and_is_gone_is_not_given_up() {
    #[derive(Debug, PartialEq)]
    enum Then {
        Nothing,
        LaterTicks,
        Replaced,
    }
    for then in [Then::Nothing, Then::LaterTicks, Then::Replaced] {
        let mut desk = Desk::new();
        let mut misled = desk.learned(WRONG, &VALUES);
        let mut made = vec![];
        let mut later = vec![];
        let mut correct = |desk: &mut Desk, misled: &mut Evolution<Pupil>, tick, value| {
            let done = misled.intervene(&mut desk.store, tick, PROMPT, Some(value));
            made.extend(done.unwrap().commits);
            misled.session().revision()
        };
        let gone = correct(&mut desk, &mut misled, 0, 0.75);
        match then {
            Then::Nothing => {}
            Then::LaterTicks => {
                for value in [2.5, 0.5] {
                    let done = misled.observe(&mut desk.store, [(PROMPT, value)]);
                    later.extend(done.unwrap().commits);
                }
                // Only the last graph changes, and it rests on both before it.
                let before = [commits(&misled)[5], misled.session().revision()];
                let mut values = (1..64).map(|n| f64::from(n) / 4.0);
                assert!(values.any(|value| correct(&mut desk, &mut misled, 5, value) != before[1]));
                assert_eq!(commits(&misled)[4..], [gone, before[0]]);
                assert_ne!(before[0], gone);
            }
            Then::Replaced => assert_ne!(correct(&mut desk, &mut misled, 0, 1.75), gone),
        }
        desk.save(MISLED, &mut misled);
        desk.read_on(READER, desk.first);
        desk.refute(FINDER);
        // Everything but that one commit.
        let mut store = Store::new();
        let first = commit(&Store::new(), &[], &learning::base(0.0)).unwrap();
        for commit in [&first].into_iter().chain(&made).chain(&later) {
            if commit.pin() != gone {
                let segment = commit.segment();
                store
                    .attach(segment.bytes().to_vec(), segment.pin(), Verify::OnRead)
                    .unwrap();
            }
        }
        let sessions = desk.sessions.clone();
        let opened = sessions.open(&desk.repo, READER, pupil(0), &store, learning::LIMITS);
        let said = opened.unwrap().unwrap().base_trust();
        let is_healthy = then == Then::Replaced;
        assert_eq!(said, if is_healthy { NONE } else { UNREAD }, "{then:?}");
    }
}
/// What an evolution gives up that nobody doubts is no wrong graph, so it hinders nobody.
#[test]
fn what_a_trusted_evolution_gave_up_hinders_nobody() {
    let mut desk = Desk::new();
    desk.refute(FINDER);
    desk.reload();
    let first = Graph::open(&desk.store, desk.first).unwrap();
    let mut one = Evolution::new(pupil(0), &first, learning::LIMITS).unwrap();
    let sessions = desk.sessions.clone();
    sessions.begin_evolution(&desk.repo, &mut one).unwrap();
    for value in VALUES {
        observe(&mut desk, &mut one, value);
    }
    let tips = [0.75, 1.75].map(|value| {
        let done = one.intervene(&mut desk.store, 0, PROMPT, Some(value));
        done.unwrap();
        one.session().revision()
    });
    desk.save("one", &mut one);
    desk.reload();
    assert!(Graph::open(&desk.store, tips[0]).is_err());
    let put = [Edit::PutNode(50, learning::body("Sum", 0.0))];
    let on = commit(&desk.store, &[desk.first], &put).unwrap();
    desk.repo.branch("side", "base").unwrap();
    desk.repo.publish("side", &on, &[]).unwrap();
    desk.read_on(READER, on.pin());
    assert_eq!(one.trust(), Trust::Unquestioned);
    assert_eq!(desk.reader(READER).base_trust(), NONE);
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
