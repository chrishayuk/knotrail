#![cfg(all(feature = "compute", feature = "sqlite"))]
//! A session on a graph that somebody else learned from a wrong result is told, and refused
//! nothing. See `docs/doubted-learning.md`, points B1 to B4.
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
use logged::{Bits, Pupil, PROMPT};
use rusqlite::Connection;
use scratch::Scratch;
use std::fs;

const NONE: BaseTrust = BaseTrust::NoKnownIssue;

fn affected(trust: &BaseTrust) -> Named {
    match trust {
        BaseTrust::Affected(suspect) => named(suspect),
        other => panic!("{other}"),
    }
}
fn wrong(trust: &BaseTrust) -> Named {
    match trust {
        BaseTrust::Wrong(suspect) => named(suspect),
        other => panic!("{other}"),
    }
}
fn found_by(name: &str) -> Vec<(String, u64)> {
    vec![(name.into(), 1)]
}
fn asked(desk: &Desk, session: &Session<Pupil>, commits: usize) -> BaseTrust {
    let sessions = &desk.sessions;
    sessions.base_trust(&desk.repo, session, commits).unwrap()
}
/// Opening, the call and the audit say the same.
fn said(desk: &mut Desk, name: &str) -> BaseTrust {
    let opened = desk.reader(name);
    let said = opened.base_trust();
    assert_eq!(asked(desk, &opened, ROOMY), said);
    assert_eq!(desk.audited(name).unwrap_or(NONE), said);
    said
}
/// One session on a graph that was learned wrongly, over all that becomes of the evolution
/// that learned it, and one on the graph that everybody began with.
#[test]
fn a_base_is_affected_until_it_is_replaced_and_wrong_from_then_on() {
    let mut desk = Desk::new();
    let tip = desk.mislead();
    desk.read_on(READER, tip);
    desk.read_on("other", desk.first);
    for name in [READER, "other", MISLED] {
        assert_eq!(desk.audited(name), None);
    }
    assert_eq!(said(&mut desk, READER), NONE);

    desk.refute(FINDER);
    let of_misled = (tip, tip, MISLED.to_string(), found_by(FINDER));
    assert_eq!(affected(&said(&mut desk, READER)), of_misled);
    assert_eq!(said(&mut desk, "other"), NONE);
    // Both began on the first graph, whatever they learned.
    assert_eq!(desk.evolution(MISLED).session().base_trust(), NONE);
    assert_eq!(desk.audited(MISLED), Some(NONE));

    desk.cure(MISLED);
    assert_eq!(wrong(&said(&mut desk, READER)), of_misled);
    assert_eq!(said(&mut desk, "other"), NONE);
    // What it learned in place of that is fine.
    let right = desk.tip(MISLED);
    assert_ne!(right, tip);
    desk.read_on("late", right);
    assert_eq!(said(&mut desk, "late"), NONE);
    // Another refutation puts all of it in doubt again.
    desk.refute("second");
    affected(&said(&mut desk, "late"));
    affected(&said(&mut desk, READER));
    desk.cure(MISLED);
    assert_eq!(wrong(&said(&mut desk, READER)).2, MISLED);
    assert_eq!(said(&mut desk, "late"), NONE);
}
/// A commit behind the base counts too, through both parents of a merge. One beside it does
/// not.
#[test]
fn everything_in_the_history_of_a_base_counts() {
    for is_cured in [false, true] {
        let mut desk = Desk::new();
        let tip = desk.mislead();
        let put = |id| [Edit::PutNode(id, learning::body("Sum", 0.0))];
        desk.repo.branch("side", "base").unwrap();
        let side = commit(&desk.store, &[desk.first], &put(50)).unwrap();
        desk.repo.publish("side", &side, &[]).unwrap();
        desk.reload();
        desk.repo.branch("merged", "side").unwrap();
        let merged = commit(&desk.store, &[side.pin(), tip], &put(50)).unwrap();
        desk.repo.publish("merged", &merged, &[]).unwrap();
        desk.reload();
        let on = commit(&desk.store, &[merged.pin()], &put(51)).unwrap();
        desk.repo.publish("merged", &on, &[]).unwrap();
        for (name, base) in [
            ("side", side.pin()),
            ("merge", merged.pin()),
            ("on", on.pin()),
        ] {
            desk.read_on(name, base);
        }
        desk.refute(FINDER);
        let tells = match is_cured {
            true => wrong,
            false => affected,
        };
        if is_cured {
            desk.cure(MISLED);
        }
        assert_eq!(said(&mut desk, "side"), NONE);
        for (name, base) in [("merge", merged.pin()), ("on", on.pin())] {
            let (given, learned, by, refuted) = tells(&said(&mut desk, name));
            assert_eq!((given, learned), (base, tip));
            assert_eq!((by.as_str(), refuted), (MISLED, found_by(FINDER)));
        }
    }
}
/// An evolution that nobody doubts moves to such a graph and away from it.
#[test]
fn a_rebase_looks_at_the_new_base() {
    let mut desk = Desk::new();
    let tip = desk.mislead();
    desk.refute(FINDER);
    let graph = Graph::open(&desk.store, desk.first).unwrap();
    let mut one = Evolution::new(pupil(0), &graph, learning::LIMITS).unwrap();
    assert_eq!(one.session().base_trust(), BaseTrust::default());
    let sessions = desk.sessions.clone();
    sessions.begin_evolution(&desk.repo, &mut one).unwrap();
    assert_eq!(one.session().base_trust(), NONE);
    observe(&mut desk, &mut one, 3.0);
    desk.save("one", &mut one);
    assert_eq!(one.session().base_trust(), NONE);

    let mut one = desk.evolution("one");
    assert_eq!(one.session().base_trust(), NONE);
    // Nobody looks in a probe, and nothing of it stays.
    one.probe(|probe| {
        probe.rebase(&mut desk.store, tip).unwrap();
        assert_eq!(probe.session().base_trust(), BaseTrust::default());
    });
    assert_eq!(one.session().base_trust(), NONE);
    one.rebase(&mut desk.store, tip).unwrap();
    affected(&one.session().base_trust());
    // It goes on and is saved, and is told again.
    assert_eq!(one.trust(), Trust::Unquestioned);
    observe(&mut desk, &mut one, 0.5);
    desk.save("one", &mut one);
    affected(&one.session().base_trust());
    let mut one = desk.evolution("one");
    assert_eq!(one.trust(), Trust::Unquestioned);
    affected(&one.session().base_trust());
    affected(&desk.audited("one").unwrap());
    desk.cure(MISLED);
    desk.reload();
    wrong(&asked(&desk, one.session(), ROOMY));
    one.rebase(&mut desk.store, desk.first).unwrap();
    assert_eq!(one.session().base_trust(), NONE);
    one.rebase(&mut desk.store, tip).unwrap();
    wrong(&one.session().base_trust());
}
/// Limits on memory at opening change no answer.
#[test]
fn limits_on_memory_leave_out_no_warning() {
    let mut desk = Desk::new();
    let tip = desk.mislead();
    let mut one = desk.learned(0, &[3.0, 2.5, 0.75]);
    one.rebase(&mut desk.store, tip).unwrap();
    observe(&mut desk, &mut one, 0.5);
    desk.save("one", &mut one);
    desk.read_on(READER, tip);
    let options = Options {
        held_ticks: 1,
        held_evidence: 1,
        ..learning::LIMITS
    };
    let look = |desk: &Desk| {
        let mut store = desk.repo.load(Verify::OnRead).unwrap();
        store.hold_at_most(1);
        let (all, repo) = (&desk.sessions, &desk.repo);
        let one = all.open_evolution(repo, "one", pupil(0), &mut store, options.clone());
        let one = one.unwrap().unwrap().session().base_trust();
        let reader = all.open(repo, READER, pupil(0), &mut store, options.clone());
        [one, reader.unwrap().unwrap().base_trust()]
    };
    assert_eq!(look(&desk), [NONE, NONE]);
    desk.refute(FINDER);
    let of_misled = (tip, tip, MISLED.to_string(), found_by(FINDER));
    look(&desk)
        .iter()
        .for_each(|said| assert_eq!(affected(said), of_misled));
    desk.cure(MISLED);
    look(&desk)
        .iter()
        .for_each(|said| assert_eq!(wrong(said), of_misled));
}
/// All ticks move, or only some, and each commit that any runs on counts.
#[test]
fn a_session_without_learning_that_moves_is_told() {
    let mut desk = Desk::new();
    let tip = desk.mislead();
    desk.read_on(READER, desk.first);
    desk.refute(FINDER);
    let mut reader = desk.reader(READER);
    assert_eq!(reader.base_trust(), NONE);
    let on = |pin: Pin| Graph::open(&desk.store, pin).unwrap();
    let (first, learned) = (on(desk.first), on(tip));
    reader.revise(&learned).unwrap();
    affected(&reader.base_trust());
    reader.revise(&first).unwrap();
    assert_eq!(reader.base_trust(), NONE);
    // The first tick stays where it was, and so it does the other way round.
    reader.revise_from(&learned, 1, None).unwrap();
    affected(&reader.base_trust());
    reader.observe(&learned, [(PROMPT, 0.5)]).unwrap();
    reader.revise_from(&first, 2, None).unwrap();
    affected(&reader.base_trust());
    let sessions = desk.sessions.clone();
    sessions.save(&mut desk.repo, READER, &mut reader).unwrap();
    affected(&said(&mut desk, READER));
    desk.cure(MISLED);
    wrong(&said(&mut desk, READER));
}
/// Learning again on a base that was learned wrongly itself does not help, and says so.
#[test]
fn learning_again_on_a_wrong_base_is_told() {
    let mut desk = Desk::new();
    let tip = desk.mislead();
    let graph = Graph::open(&desk.store, tip).unwrap();
    let mut on = Evolution::new(pupil(0), &graph, learning::LIMITS).unwrap();
    observe(&mut desk, &mut on, 3.0);
    desk.save("on", &mut on);
    desk.refute(FINDER);
    affected(&desk.evolution("on").session().base_trust());
    desk.cure(MISLED);
    let cured = desk.cure("on");
    assert_eq!(wrong(&cured.session().base_trust()).2, MISLED);
    wrong(&desk.evolution("on").session().base_trust());

    desk.refute("second");
    desk.cure(MISLED);
    let mut moved = desk.evolution("on");
    moved
        .begin_again(&desk.store, Some(desk.first), [])
        .unwrap();
    while !moved.learn_again(&mut desk.store).unwrap().is_complete() {}
    desk.save("on", &mut moved);
    assert_eq!(moved.session().base_trust(), NONE);
    assert_eq!(desk.evolution("on").session().base_trust(), NONE);
}
/// However little may be looked at, a limit gives a warning or says that it was reached.
#[test]
fn a_limit_never_looks_like_no_known_issue() {
    let mut desk = Desk::new();
    let tip = desk.mislead();
    desk.read_on(READER, tip);
    desk.read_on("other", desk.first);
    desk.refute(FINDER);
    desk.cure(MISLED);
    let limit = BaseTrust::NotKnown(Unsure::Limit);
    for name in [READER, "other"] {
        let session = desk.reader(name);
        let whole = asked(&desk, &session, ROOMY);
        assert_eq!(asked(&desk, &session, 0), limit);
        let mut enough = 0;
        for commits in 0..100 {
            let said = asked(&desk, &session, commits);
            let all = Repository::check_bases(&desk.file(), commits).unwrap();
            for said in [&said, &all.iter().find(|one| one.0 == name).unwrap().1] {
                if whole == NONE {
                    assert!(*said == limit || *said == NONE, "{commits}: {said}");
                } else {
                    assert_ne!(*said, NONE, "{commits}");
                }
            }
            enough += u64::from(said == whole);
        }
        assert!(enough > 0 && enough < 100, "{name}: {enough}");
    }
}
/// The logs are short and fit. What was learned wrongly is far behind the base.
#[test]
fn a_long_history_that_is_cut_is_not_known() {
    const FAR: usize = 20;
    let mut desk = Desk::new();
    let tip = desk.mislead();
    desk.repo.branch("side", "base").unwrap();
    let put = |id| [Edit::PutNode(id, learning::body("Sum", 0.0))];
    let merged = commit(&desk.store, &[desk.first, tip], &put(50)).unwrap();
    desk.repo.publish("side", &merged, &[]).unwrap();
    let mut newest = merged.pin();
    for id in 0..FAR as u64 {
        desk.reload();
        let next = commit(&desk.store, &[newest], &put(60 + id)).unwrap();
        desk.repo.publish("side", &next, &[]).unwrap();
        newest = next.pin();
    }
    desk.read_on(READER, newest);
    desk.refute(FINDER);
    let session = desk.reader(READER);
    let limit = BaseTrust::NotKnown(Unsure::Limit);
    for commits in 1..=FAR {
        assert_eq!(asked(&desk, &session, commits), limit, "{commits}");
        let all = Repository::check_bases(&desk.file(), commits).unwrap();
        assert!(all.contains(&(READER.into(), limit.clone())), "{commits}");
    }
    assert_eq!(affected(&said(&mut desk, READER)).1, tip);
}
/// What cannot be read is said, whether it is a log, a branch or the row of a session.
#[test]
fn a_log_that_cannot_be_read_is_not_known() {
    const OF: &str = "session=(SELECT id FROM knotrail_session WHERE name='misled')";
    let harms = [
        format!("DELETE FROM knotrail_log WHERE number=2 AND {OF}"),
        format!("UPDATE knotrail_log SET digest=zeroblob(32) WHERE number=3 AND {OF}"),
        "DELETE FROM knotrail_head WHERE branch LIKE 'knotrail/replaced/%'".into(),
        "UPDATE knotrail_session SET digest=zeroblob(32) WHERE name='misled'".into(),
    ];
    for (n, harm) in harms.iter().enumerate() {
        let mut desk = Desk::new();
        desk.mislead();
        desk.read_on("other", desk.first);
        desk.refute(FINDER);
        desk.cure(MISLED);
        let session = desk.reader("other");
        assert_eq!(asked(&desk, &session, ROOMY), NONE);
        let db = Connection::open(desk.file()).unwrap();
        db.execute_batch(harm).unwrap();
        let unread = BaseTrust::NotKnown(Unsure::Unread);
        assert_eq!(asked(&desk, &session, ROOMY), unread, "{harm}");
        if n < 2 {
            // Its own log is whole, so it opens and says so too.
            assert_eq!(desk.audited("other"), Some(unread.clone()), "{harm}");
            assert_eq!(desk.reader("other").base_trust(), unread, "{harm}");
        }
    }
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
    assert_eq!(said(&mut desk, "side"), NONE);
    // Only the second commit names the first one, beside the directory.
    let db = Connection::open(desk.file()).unwrap();
    let parts: Vec<(i64, Vec<u8>)> = {
        let mut all = db.prepare("SELECT part,data FROM knotrail_part").unwrap();
        let all = all.query_map([], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
        all.map(Result::unwrap).collect()
    };
    let mut unread = 0;
    for (part, data) in &parts {
        for at in 0..data.len().saturating_sub(31) {
            if data[at..at + 32] != chain[1] {
                continue;
            }
            let set = |data: &[u8]| {
                let set = "UPDATE knotrail_part SET data=?2 WHERE part=?1";
                db.execute(set, rusqlite::params![part, data]).unwrap();
            };
            let mut harmed = data.clone();
            harmed[at] ^= 1;
            set(&harmed);
            let mut store = desk.repo.load(Verify::OnRead);
            if let Ok(store) = &mut store {
                let sessions = desk.sessions.clone();
                let opened = sessions.open(&desk.repo, "side", pupil(0), store, learning::LIMITS);
                if let Ok(Some(opened)) = opened {
                    assert_eq!(opened.base_trust(), BaseTrust::NotKnown(Unsure::Unread));
                    assert_eq!(asked(&desk, &opened, ROOMY), opened.base_trust());
                    unread += 1;
                }
            }
            set(data);
        }
    }
    assert!(unread > 0, "nothing was damaged");
    assert_eq!(said(&mut desk, "side"), NONE);
}
/// A correction derived the graphs in the middle anew, and another one did so again. No tick
/// runs on the first ones any more, and no entry names them.
#[test]
fn graphs_that_a_correction_replaced_are_in_doubt() {
    let mut desk = Desk::new();
    let mut misled = desk.learned(WRONG, &VALUES);
    let commits = |evolution: &Evolution<Pupil>| -> Vec<Pin> {
        let session = evolution.session();
        let ticks = 0..session.ticks();
        ticks
            .map(|tick| session.revision_at(tick).unwrap())
            .collect()
    };
    desk.save(MISLED, &mut misled);
    let mut gone = vec![commits(&misled)];
    for value in [0.75, 1.75] {
        misled
            .intervene(&mut desk.store, 0, PROMPT, Some(value))
            .unwrap();
        gone.push(commits(&misled));
        desk.save(MISLED, &mut misled);
    }
    let middle = gone[1][2];
    assert!(middle != gone[0][2] && middle != gone[2][2] && middle != desk.first);
    let log = desk.sessions.log(&desk.repo, MISLED).unwrap().unwrap();
    assert!(log.entries().iter().all(|entry| entry.commit() != middle));
    desk.read_on(READER, middle);
    desk.refute(FINDER);
    assert_eq!(affected(&said(&mut desk, READER)).2, MISLED);
    // Learning again did not replace these, so nothing confirms it.
    desk.cure(MISLED);
    affected(&said(&mut desk, READER));
}
/// Without the table of refutations nobody knows that something was replaced. It is still
/// said that the graph may be wrong.
#[test]
fn a_lost_table_weakens_a_warning_and_ends_none() {
    let mut desk = Desk::new();
    let tip = desk.mislead();
    desk.read_on(READER, tip);
    desk.refute(FINDER);
    desk.cure(MISLED);
    wrong(&said(&mut desk, READER));
    let db = Connection::open(desk.file()).unwrap();
    db.execute_batch("DROP TABLE knotrail_doubt").unwrap();
    affected(&said(&mut desk, READER));
}
/// Somebody else finds a wrong result while the session runs.
#[test]
fn what_was_said_does_not_outlive_another_refutation() {
    let mut desk = Desk::new();
    let tip = desk.mislead();
    desk.read_on(READER, tip);
    let mut reader = desk.reader(READER);
    let mut mover = desk.reader(READER);
    assert_eq!(reader.base_trust(), NONE);
    let graph = Graph::open(&desk.store, desk.first).unwrap();
    mover.revise(&graph).unwrap();
    assert_eq!(mover.base_trust(), NONE);
    desk.refute(FINDER);
    // Neither has done anything since.
    let not_asked = BaseTrust::NotKnown(Unsure::NotAsked);
    assert_eq!(reader.base_trust(), not_asked);
    assert_eq!(mover.base_trust(), not_asked);
    let graph = Graph::open(&desk.store, tip).unwrap();
    mover.revise(&graph).unwrap();
    assert_ne!(mover.base_trust(), NONE);
    affected(&asked(&desk, &reader, ROOMY));
    reader.observe(&graph, [(PROMPT, 7.0)]).unwrap();
    desk.save_reader(READER, &mut reader);
    assert_eq!(reader.base_trust(), BaseTrust::NotKnown(Unsure::NotAsked));
    affected(&said(&mut desk, READER));
}
/// The look writes nothing, and a session that is warned goes on as one that is not.
#[test]
fn a_warning_changes_nothing() {
    let mut desk = Desk::new();
    let tip = desk.mislead();
    desk.read_on(READER, tip);
    desk.refute(FINDER);
    desk.cure(MISLED);
    let mut reader = desk.reader(READER);
    let heads = desk.repo.branches().unwrap();
    let before = bytes(&desk.scratch.0);
    wrong(&asked(&desk, &reader, ROOMY));
    wrong(&desk.reader(READER).base_trust());
    wrong(&desk.audited(READER).unwrap());
    assert!(before == bytes(&desk.scratch.0), "something was written");

    let graph = Graph::open(&desk.store, tip).unwrap();
    let mut plain = Session::new(pupil(0), &graph, learning::LIMITS).unwrap();
    plain.observe(&graph, [(PROMPT, 1.0)]).unwrap();
    for session in [&mut reader, &mut plain] {
        session.observe(&graph, [(PROMPT, 0.25)]).unwrap();
        session.settle(&graph).unwrap();
    }
    assert_eq!(logged::seen(&reader), logged::seen(&plain));
    let sessions = desk.sessions.clone();
    sessions.save(&mut desk.repo, READER, &mut reader).unwrap();
    wrong(&reader.base_trust());
    let mut again = desk.reader(READER);
    let graph = Graph::open(&desk.store, tip).unwrap();
    again.settle(&graph).unwrap();
    assert_eq!(logged::seen(&again), logged::seen(&plain));
    assert_eq!(desk.repo.branches().unwrap(), heads);
    Repository::check_sessions(&desk.file()).unwrap();
}
/// In this file an evolution learned again, and then v0.9.0 saved another one that learned
/// the same wrong graphs. See `foreign_evolutions.rs`.
#[test]
fn a_file_that_an_earlier_version_wrote_to_is_told_of() {
    let scratch = Scratch::new();
    let file = scratch.0.join("graph");
    fs::write(&file, include_bytes!("data/evolved-0.9.0.db")).unwrap();
    let mut desk = Desk::at(scratch);
    let late = desk.tip("late");
    assert_ne!(late, desk.tip("main"));
    desk.read_on(READER, late);
    let (base, learned, by, refuted) = wrong(&said(&mut desk, READER));
    assert_eq!((base, learned), (late, late));
    assert_eq!((by.as_str(), refuted), ("main", found_by("other")));
    // What only that version saved is in doubt.
    let mut store = desk.repo.load(Verify::OnRead).unwrap();
    let sessions = desk.sessions.clone();
    let opened =
        sessions.open_evolution(&desk.repo, "late", pupil(0), &mut store, learning::LIMITS);
    let opened = opened.unwrap().unwrap();
    assert_eq!(opened.trust(), Trust::Doubtful);
    assert_eq!(opened.session().base_trust(), NONE);
}
/// A repository in memory lends nobody a connection to look with, and says so. The call looks.
#[test]
fn a_repository_in_memory_is_asked_by_the_caller() {
    let mut desk = Desk::new();
    desk.repo = Repository::create(":memory:".as_ref(), Durability::System).unwrap();
    let first = commit(&Store::new(), &[], &learning::base(0.0)).unwrap();
    desk.repo.publish("base", &first, &[]).unwrap();
    desk.sessions = Sessions::of(&mut desk.repo, Bits, 1 << 24).unwrap().into();
    let tip = desk.mislead();
    desk.read_on(READER, tip);
    assert_eq!(desk.reader(READER).base_trust(), BaseTrust::default());
    desk.refute(FINDER);
    let reader = desk.reader(READER);
    assert_eq!(reader.base_trust(), BaseTrust::default());
    affected(&asked(&desk, &reader, ROOMY));
    let elsewhere = Desk::new();
    let refused = elsewhere.sessions.base_trust(&desk.repo, &reader, ROOMY);
    assert!(refused.is_err());
}
