#![cfg(all(feature = "compute", feature = "sqlite"))]
//! A receipt that found a difference ends every saved result. If the file is damaged too,
//! that must not give back pages of somebody else, and no wrong result may come back.
#[allow(dead_code)]
#[path = "saved/damaged.rs"]
mod damaged;
#[allow(dead_code)]
#[path = "saved/desk.rs"]
mod desk;
#[allow(dead_code)]
mod learning;
#[allow(dead_code)]
mod logged;
#[allow(dead_code)]
mod saved;
#[path = "saved/scratch.rs"]
mod scratch;

use damaged::Damaged;
use knotrail::{
    compute::{tables::Failed, *},
    ordered2::*,
};
use learning::{base, LIMITS};
use logged::{seen, Bits, Pupil, Seen, PROMPT, WAITS};
use rusqlite::{types::Value, Connection};
use scratch::Scratch;
use std::{collections::BTreeMap, fs, sync::atomic::Ordering::Relaxed, sync::Arc};

const NAMES: [&str; 2] = ["main", "other"];
const ROOMY: u64 = 1 << 24;
/// The rows of these are on several pages.
const TICKS: u64 = 60;
const WRONG: u64 = 1;

fn drifting(drift: u64) -> Pupil {
    let ops = Pupil::default();
    ops.drift.store(drift, Relaxed);
    ops
}
fn told(drift: u64, graph: &Graph<'_>) -> Session<Pupil> {
    let mut session = Session::new(drifting(drift), graph, LIMITS).unwrap();
    for tick in 0..TICKS {
        let values = [(PROMPT, 1.0 / (tick + 1) as f64), (WAITS, 1.0)];
        session.observe(graph, values).unwrap();
    }
    session.settle(graph).unwrap();
    session
}
fn shelf(damaged: &Damaged) -> (Repository, Arc<Sessions<Bits>>) {
    let mut repo = Repository::open(&damaged.file(), Durability::System).unwrap();
    let sessions = Sessions::of(&mut repo, Bits, ROOMY).unwrap();
    (repo, Arc::new(sessions))
}
fn open(damaged: &Damaged, name: &str) -> Option<Session<Pupil>> {
    let (repo, sessions) = shelf(damaged);
    let opened = sessions.open(&repo, name, drifting(0), &damaged.store, LIMITS);
    opened.ok()?
}
fn settled(mut session: Session<Pupil>, graph: &Graph<'_>) -> Seen {
    session.settle(graph).unwrap();
    for (tick, id) in (0..session.ticks()).flat_map(|t| (1..=8).map(move |id| (t, id))) {
        if session.status(tick, id) == Some(Status::Lost) {
            session.demand(graph, tick, [id]).unwrap();
        }
    }
    seen(&session)
}
/// Two sessions with wrong results in one file, and the receipt that found it out.
fn refuted() -> (Damaged, Receipt) {
    let scratch = Scratch::new();
    let mut repo = Repository::create(&scratch.0.join("graph"), Durability::System).unwrap();
    let first = commit(&Store::new(), &[], &base(0.0)).unwrap();
    repo.publish("base", &first, &[]).unwrap();
    let store = repo.load(Verify::Now).unwrap();
    let graph = Graph::open(&store, first.pin()).unwrap();
    let sessions = Sessions::of(&mut repo, Bits, ROOMY).unwrap();
    for name in NAMES {
        let mut session = told(WRONG, &graph);
        sessions.save(&mut repo, name, &mut session).unwrap();
        if name == NAMES[0] {
            let checkpoint = session.checkpoint(&graph, &Bits).unwrap();
            sessions
                .save_checkpoint(&mut repo, name, &mut session, &checkpoint)
                .unwrap();
        }
    }
    let log = sessions.log(&repo, NAMES[0]).unwrap().unwrap();
    let entry = log.entries().last().unwrap().number();
    let free = Budget::UNLIMITED;
    let receipt = log.verify_session(entry, drifting(0), &Bits, &store, LIMITS, free);
    let receipt = receipt.unwrap();
    assert!(receipt.finding.is_some());
    drop((sessions, repo));
    let whole = fs::read(scratch.0.join("graph")).unwrap();
    let damaged = Damaged {
        scratch,
        store,
        tip: first.pin(),
        whole,
        ticks: TICKS,
    };
    (damaged, receipt)
}
/// All that nobody can make again.
fn evidence(damaged: &Damaged) -> Vec<Vec<Value>> {
    let db = Connection::open(damaged.file()).unwrap();
    let mut all = vec![];
    for table in ["knotrail_log", "knotrail_checkpoint", "knotrail_head"] {
        let mut rows = db
            .prepare(&format!("SELECT * FROM {table} NOT INDEXED"))
            .unwrap();
        let columns = rows.column_count();
        let row = |r: &rusqlite::Row<'_>| (0..columns).map(|i| r.get(i)).collect();
        all.extend(rows.query_map([], row).unwrap().map(Result::unwrap));
    }
    all
}
fn is_sound(damaged: &Damaged) -> bool {
    let db = Connection::open(damaged.file()).unwrap();
    let said: rusqlite::Result<String> =
        db.query_row("PRAGMA integrity_check(1)", [], |r| r.get(0));
    said.is_ok_and(|said| said == "ok")
}
#[test]
fn ending_wrong_results_in_a_damaged_file_loses_nothing_else() {
    let (damaged, receipt) = refuted();
    let graph = damaged.graph();
    let right = seen(&told(0, &graph));
    let (mut ends, mut wrong) = (BTreeMap::<String, u64>::new(), vec![]);
    for tree in [
        "knotrail_tick",
        "knotrail_placed",
        "knotrail_placed_until",
        "knotrail_result",
        "sqlite_autoindex_knotrail_result_1",
        "knotrail_derived",
    ] {
        let foreign = damaged.foreign(tree);
        let step = foreign.len().div_ceil(16).max(1);
        let foreign = foreign.into_iter().step_by(step);
        for damage in foreign.chain(damaged.damages(tree)) {
            damaged.exchange(0, 0);
            let mut session = open(&damaged, NAMES[0]).unwrap();
            assert_eq!(session.admit(&receipt), Ok(true));
            damaged.damage(damage);
            let (before, bytes) = (evidence(&damaged), fs::read(damaged.file()).unwrap());
            let (mut repo, sessions) = shelf(&damaged);
            let saved = sessions.save(&mut repo, NAMES[0], &mut session);
            drop((repo, sessions));

            let end = match &saved {
                Ok(()) => "saved",
                Err(Failed::File(_)) => "refused by name",
                Err(_) => "otherwise",
            };
            *ends.entry(format!("{tree} {end}")).or_default() += 1;
            let is_right = match end {
                "saved" => {
                    let now = evidence(&damaged);
                    let told = NAMES.map(|name| open(&damaged, name));
                    before.iter().all(|row| now.contains(row))
                        && is_sound(&damaged)
                        && told
                            .into_iter()
                            .all(|s| s.is_some_and(|s| settled(s, &graph) == right))
                }
                "refused by name" => fs::read(damaged.file()).unwrap() == bytes,
                _ => false,
            };
            if !is_right {
                wrong.push(format!("{tree} {damage:?}: {saved:?}"));
            }
        }
    }
    println!("{ends:#?}");
    let count = |end| {
        let ends = ends.iter().filter(|(kind, _)| kind.ends_with(end));
        ends.map(|(_, count)| count).sum::<u64>()
    };
    assert!(wrong.is_empty(), "{}: {wrong:#?}", wrong.len());
    assert!(count("refused by name") > 0 && count("saved") > 0);
}
/// What the repository remembers of the saves before says nothing about results.
#[test]
fn saves_that_go_on_use_nothing_from_before_a_refutation() {
    const MORE: u64 = 6;
    let (damaged, receipt) = refuted();
    let graph = damaged.graph();
    let tell = |session: &mut Session<Pupil>, turn: u64| {
        let values = [(PROMPT, turn as f64 / 7.0), (WAITS, 1.0)];
        session.observe(&graph, values).unwrap();
        session.settle(&graph).unwrap();
    };
    let mut right = told(0, &graph);
    let (mut repo, sessions) = shelf(&damaged);
    let mut all = NAMES.map(|name| {
        let opened = sessions.open(&repo, name, drifting(0), &damaged.store, LIMITS);
        (name, opened.unwrap().unwrap())
    });
    for turn in 0..3 * MORE {
        // Both have gone on for a while, and go on after it.
        if turn == MORE {
            assert_eq!(all[0].1.admit(&receipt), Ok(true));
        }
        if turn == 2 * MORE {
            // One that was opened before holds what it took from the wrong results.
            for (name, session) in &mut all {
                let opened = sessions.open(&repo, name, drifting(0), &damaged.store, LIMITS);
                *session = opened.unwrap().unwrap();
            }
        }
        for (name, session) in &mut all {
            tell(session, turn);
            sessions.save(&mut repo, name, session).unwrap();
            // At once, since a later save puts a count right that this one left wrong.
            let lineage = repo.lineage();
            let db = Connection::open(damaged.file()).unwrap();
            let tx = db.unchecked_transaction().unwrap();
            for name in NAMES {
                let serving = tables::audit(&tx, &lineage, name).unwrap();
                assert!(serving.lost.is_empty() && serving.stranded.is_empty());
            }
        }
        tell(&mut right, turn);
        for name in NAMES {
            sessions.look(&repo, name).unwrap().unwrap();
        }
    }
    drop((repo, sessions, all));
    assert!(is_sound(&damaged));
    let right = seen(&right);
    for name in NAMES {
        assert_eq!(
            settled(open(&damaged, name).unwrap(), &graph),
            right,
            "{name}"
        );
        let (repo, _) = shelf(&damaged);
        let lineage = repo.lineage();
        drop(repo);
        let mut db = Connection::open(damaged.file()).unwrap();
        let tx = db.transaction().unwrap();
        let serving = tables::audit(&tx, &lineage, name).unwrap();
        assert!(
            serving.lost.is_empty() && serving.stranded.is_empty(),
            "{name}"
        );
        assert!(serving.other_methods.is_empty(), "{name}");
    }
}
