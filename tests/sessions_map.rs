#![cfg(all(feature = "compute", feature = "sqlite"))]
//! A tree of results that names a page of another tree, or one of its own twice. Dropping
//! the results would give back what belongs to somebody else. So whatever is done with
//! such a file, its graphs and everything that a session was told are there afterwards.
#[allow(dead_code)]
#[path = "saved/damaged.rs"]
mod damaged;
#[path = "saved/desk.rs"]
mod desk;
#[allow(dead_code)]
mod saved;
#[path = "saved/scratch.rs"]
mod scratch;

use damaged::{answers, open, shelf, Act, Damage, Damaged, NAMES};
use knotrail::{
    compute::{tables::Failed, DeclaredIndex, Session, Sessions, Unopened},
    ordered2::{Damage as Part, Durability, Failure, Note, Repository, Verify},
    Pin,
};
use rusqlite::{types::Value, Connection};
use saved::{Bytes, Sums, LIMITS};
use std::{collections::BTreeMap, env, fs, path::Path, sync::Arc};

const TREES: [&str; 6] = [
    "knotrail_tick",
    "knotrail_placed",
    "knotrail_placed_until",
    "knotrail_result",
    "sqlite_autoindex_knotrail_result_1",
    "knotrail_derived",
];
const TICKS: u64 = 40;
/// How many of each kind are tried on each tree, unless all are asked for.
const EACH: usize = 12;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Then {
    Save,
    /// The same with a session that was opened before the damage.
    SaveFromMemory,
    Forget,
}
/// All that nobody can make again.
fn evidence(damaged: &Damaged) -> Vec<Vec<Value>> {
    let db = Connection::open(damaged.file()).unwrap();
    let mut all = vec![];
    for table in ["knotrail_log", "knotrail_session"] {
        let sql = format!("SELECT * FROM {table} NOT INDEXED");
        let mut rows = db.prepare(&sql).unwrap();
        let columns = rows.column_count();
        let row = |r: &rusqlite::Row<'_>| (0..columns).map(|i| r.get(i)).collect();
        all.extend(rows.query_map([], row).unwrap().map(Result::unwrap));
    }
    all
}
fn run(damaged: &Damaged, damage: Damage, then: Then) -> Result<(), Failed> {
    damaged.exchange(0, 0);
    let mut s = {
        if then != Then::SaveFromMemory {
            damaged.damage(damage);
        }
        let (repo, sessions) = shelf(&damaged.file());
        let options = Act::GoOn.options();
        let opened = sessions.open(&repo, NAMES[0], Sums, &damaged.store, options);
        match opened {
            Ok(s) => s.unwrap(),
            Err(Unopened::Saved(failed)) => return Err(failed),
            Err(other) => panic!("{other:?}"),
        }
    };
    if then == Then::SaveFromMemory {
        damaged.damage(damage);
    }
    let (mut repo, sessions) = shelf(&damaged.file());
    if then == Then::Forget {
        return sessions.forget_results(&mut repo);
    }
    Act::GoOn.run(&mut s, &damaged.graph());
    sessions.save(&mut repo, NAMES[0], &mut s)
}
#[test]
fn a_page_of_somebody_else_is_never_given_back() {
    let damaged = Damaged::of(NAMES.len(), TICKS);
    damaged.exchange(0, 0);
    let whole = evidence(&damaged);
    let untouched = [0, 1, 2].map(|number| damaged.right(number, &[]));
    let right = damaged.right(0, &[Act::GoOn]);
    let authority: Vec<usize> = ["knotrail_log", "knotrail_session", "knotrail_tick"]
        .iter()
        .flat_map(|tree| damaged.pages(tree))
        .filter_map(|rows| rows.first().map(|row| row / damaged::PAGE + 1))
        .collect();
    let (mut wrong, mut unmet) = (vec![], vec![]);
    let mut ends = BTreeMap::<String, u64>::new();
    for tree in TREES {
        let (twice, child): (Vec<_>, Vec<_>) = damaged
            .foreign(tree)
            .into_iter()
            .partition(|damage| matches!(damage, Damage::Twice(..)));
        for damages in [twice, child] {
            let step = match env::var_os("KNOTRAIL_LONG") {
                Some(_) => 1,
                None => damages.len().div_ceil(EACH).max(1),
            };
            for damage in damages.into_iter().step_by(step) {
                let is_theirs = match damage {
                    Damage::Child(at, bit) => {
                        authority.contains(&(damaged.number::<4>(at) ^ (1 << bit)))
                    }
                    _ => false,
                };
                for then in [Then::Save, Then::SaveFromMemory, Then::Forget] {
                    let case = format!("{tree} {damage:?} {then:?}");
                    let done = run(&damaged, damage, then);
                    let end: String = match &done {
                        Ok(()) => "done".into(),
                        Err(Failed::File(_)) => "refused by name".into(),
                        Err(failed) => {
                            wrong.push(format!("{case}: {failed:?}"));
                            "refused otherwise".into()
                        }
                    };
                    *ends.entry(format!("{then:?} {end}")).or_default() += 1;
                    let repo = Repository::open(&damaged.file(), Durability::System).unwrap();
                    let is_whole = repo
                        .load(Verify::Now)
                        .and_then(|store| repo.check_heads(&store, 9))
                        .is_ok();
                    drop(repo);
                    if !is_whole {
                        wrong.push(format!("{case}: a graph is lost"));
                    }
                    let is_saved = done.is_ok() && then != Then::Forget;
                    let now = evidence(&damaged);
                    if !is_saved && now != whole {
                        wrong.push(format!("{case}: the log is another one"));
                    }
                    // The row of the session that was saved is the only other one.
                    let gone = whole.iter().filter(|row| !now.contains(row)).count();
                    if gone > usize::from(is_saved) {
                        let list = match is_theirs && is_saved {
                            true => &mut unmet,
                            false => &mut wrong,
                        };
                        list.push(format!("{case}: {gone} entries are gone"));
                    }
                    for (number, name) in NAMES.iter().enumerate() {
                        let is = match number {
                            0 if is_saved => &right,
                            number => &untouched[number],
                        };
                        if damaged.told(name).as_ref() != Some(is) {
                            // Known and open: a save that contradicts nothing writes its
                            // rows into a page of the log.
                            let is_known = is_theirs && is_saved && number != 0;
                            let list = if is_known { &mut unmet } else { &mut wrong };
                            list.push(format!("{case}: {name} is another one"));
                        }
                    }
                }
            }
        }
    }
    println!("{ends:#?}, known and open: {unmet:#?}");
    assert!(
        wrong.is_empty(),
        "{}: {:#?}",
        wrong.len(),
        &wrong[..wrong.len().min(20)]
    );
}
/// Rows of ticks that are lost are written again, all of them. If their tree names a page
/// of the log, they would go into it.
#[test]
fn lost_ticks_are_not_written_into_a_page_of_somebody_else() {
    let damaged = Damaged::of(NAMES.len(), TICKS);
    damaged.exchange(0, 0);
    let whole = evidence(&damaged);
    let g = damaged.graph();
    let (mut wrong, mut refused) = (vec![], 0);
    let children = damaged.foreign("knotrail_tick").into_iter();
    for damage in children.filter(|damage| matches!(damage, Damage::Child(..))) {
        for (number, name) in NAMES.iter().enumerate() {
            damaged.exchange(0, 0);
            let mut s = {
                let (repo, sessions) = shelf(&damaged.file());
                open(&repo, &sessions, name, LIMITS, &damaged.store)
            };
            damaged.damage(damage);
            let (mut repo, sessions) = shelf(&damaged.file());
            // No new tick, but some of every page.
            for tick in (0..TICKS).step_by(5) {
                s.intervene(&g, tick, 2, Some(50)).unwrap();
            }
            let saved = sessions.save(&mut repo, name, &mut s);
            drop((repo, sessions));
            let case = format!("{damage:?} {number}");
            let now = evidence(&damaged);
            let gone = whole.iter().filter(|row| !now.contains(row)).count();
            if gone > usize::from(saved.is_ok()) {
                wrong.push(format!("{case}: {gone} are gone, {saved:?}"));
            }
            match saved {
                Ok(()) if damaged.told(name).is_none() => {
                    wrong.push(format!("{case}: saved, and nobody can open it"));
                }
                Ok(()) => {}
                Err(Failed::File(_)) => refused += 1,
                Err(failed) => wrong.push(format!("{case}: {failed:?}")),
            }
        }
    }
    assert!(refused > 0);
    assert!(
        wrong.is_empty(),
        "{}: {:#?}",
        wrong.len(),
        &wrong[..wrong.len().min(20)]
    );
}
/// SQLite only says that a file is malformed. Whoever opens is told what is damaged.
#[test]
fn opening_names_the_damage() {
    let damaged = Damaged::of(NAMES.len(), TICKS);
    let right = damaged.right(0, &[]);
    let mut wrong = vec![];
    let mut ends = BTreeMap::<&str, u64>::new();
    for tree in [
        "knotrail_session",
        "sqlite_autoindex_knotrail_session_1",
        "knotrail_log",
        "knotrail_tick",
    ] {
        let pages = damaged.pages(tree).into_iter();
        let pages = pages.filter_map(|rows| rows.first().map(|row| row / damaged::PAGE));
        let broken = pages.map(|page| Damage::Break(page * damaged::PAGE));
        for damage in broken.chain(damaged.foreign(tree)) {
            damaged.damage(damage);
            let Ok(mut repo) = Repository::open(&damaged.file(), Durability::System) else {
                *ends.entry("no repository").or_default() += 1;
                continue;
            };
            let Ok(sessions) = Sessions::of(&mut repo, Bytes, desk::ROOMY) else {
                *ends.entry("no sessions").or_default() += 1;
                continue;
            };
            let sessions = Arc::new(sessions);
            let opened = sessions.open(&repo, NAMES[0], Sums, &damaged.store, LIMITS);
            let told = opened.map(|s| s.map(|mut s| answers(&mut s, &damaged.graph()) == right));
            let end = match told {
                Ok(Some(true)) => "right",
                Err(Unopened::Saved(Failed::File(_))) => "refused by name",
                Err(Unopened::Saved(Failed::Unread(_) | Failed::Session)) => "refused by name",
                Err(Unopened::Saved(Failed::Store(Failure::Damaged(Part::Sessions)))) => {
                    "refused by name"
                }
                other => {
                    wrong.push(format!("{tree} {damage:?}: {other:?}"));
                    "otherwise"
                }
            };
            *ends.entry(end).or_default() += 1;
        }
    }
    println!("{ends:?}");
    assert!(
        wrong.is_empty(),
        "{}: {:#?}",
        wrong.len(),
        &wrong[..wrong.len().min(20)]
    );
}
/// Everything that writes to a repository, with what it says.
fn writes(
    repo: &mut Repository,
    sessions: &Arc<Sessions<Bytes>>,
    damaged: &Damaged,
    healthy: &mut Session<Sums>,
) -> Vec<(&'static str, Result<(), Failed>)> {
    let (store, tip) = (&damaged.store, damaged.tip);
    let next = desk::wider(store, tip);
    let note = Note {
        kind: "why".into(),
        data: vec![1],
    };
    let index = DeclaredIndex::build(&Sums, &damaged.graph()).unwrap();
    let said = |done: Result<Pin, Failure>| Ok(done.map(drop)?);
    let mut done = vec![
        ("save", sessions.save(repo, NAMES[1], healthy)),
        ("index", sessions.save_index(repo, NAMES[1], &index)),
        ("forget", sessions.forget_results(repo)),
        ("notes", repo.add_notes(&[note]).map_err(Failed::from)),
        ("branch_at", said(repo.branch_at("main", tip, store))),
        ("branch", said(repo.branch("one", "main"))),
        ("publish", said(repo.publish("main", &next, &[]))),
        ("packed", said(repo.publish_packed("one", &next, &[]))),
    ];
    let whole = repo.load(Verify::Now).unwrap();
    let compacted = repo.compact(&whole, &[], 9);
    done.push(("compact", compacted.map(drop).map_err(Failed::from)));
    done
}
fn is_given_up(done: &Result<(), Failed>) -> bool {
    matches!(done, Err(Failed::File(_)))
}
/// One session met the damage. From then on this repository takes no write, also not from
/// a session that is healthy, and everything that only reads goes on.
#[test]
fn after_the_file_was_given_up_nothing_is_written() {
    let damaged = Damaged::of(NAMES.len(), TICKS);
    let twice = damaged.foreign("knotrail_placed").into_iter();
    let mut damage = twice.filter(|damage| matches!(damage, Damage::Twice(..)));
    let damage = damage.next_back().unwrap();
    damaged.damage(damage);
    let (mut repo, sessions) = shelf(&damaged.file());
    let mut healthy = open(&repo, &sessions, NAMES[1], LIMITS, &damaged.store);
    Act::GoOn.run(&mut healthy, &damaged.graph());
    let refused = sessions.forget_results(&mut repo);
    assert!(is_given_up(&refused), "{refused:?}");

    let all = || fs::read_dir(&damaged.scratch.0).unwrap().count();
    let before = (evidence(&damaged), repo.branches().unwrap(), all());
    for (call, done) in writes(&mut repo, &sessions, &damaged, &mut healthy) {
        assert!(is_given_up(&done), "{call}: {done:?}");
    }
    let after = (evidence(&damaged), repo.branches().unwrap(), all());
    assert!(before == after, "something was written");

    // The ways out.
    let store = repo.load(Verify::Now).unwrap();
    repo.check_heads(&store, 9).unwrap();
    sessions.look(&repo, NAMES[1]).unwrap().unwrap();
    let mut again = open(&repo, &sessions, NAMES[1], LIMITS, &store);
    let right = damaged.right(1, &[]);
    assert!(answers(&mut again, &damaged.graph()) == right);
    let copy = repo.backup(&damaged.scratch.0.join("copy")).unwrap();
    assert_eq!(copy.branches().unwrap(), repo.branches().unwrap());

    // It is in memory only. Whoever opens the file finds out for himself.
    let mut other = Repository::open(&damaged.file(), Durability::System).unwrap();
    other.add_notes(&[]).unwrap();
}
/// Damage that was repaired, and a refusal for another reason, are no reason to give up.
#[test]
fn a_file_that_was_repaired_takes_every_write() {
    let damaged = Damaged::new();
    let (one, other) = damaged.pairs("knotrail_placed")[0];
    damaged.exchange(one, other);
    let (mut repo, sessions) = shelf(&damaged.file());
    let mut healthy = open(&repo, &sessions, NAMES[1], LIMITS, &damaged.store);
    Act::GoOn.run(&mut healthy, &damaged.graph());
    sessions.forget_results(&mut repo).unwrap();
    repo.branch("one", "nobody").unwrap_err();
    for (call, done) in writes(&mut repo, &sessions, &damaged, &mut healthy) {
        assert!(done.is_ok(), "{call}: {done:?}");
    }
}
/// What SQLite says of the whole file, without a limit.
fn check(file: &Path) -> Vec<String> {
    let db = Connection::open(file).unwrap();
    let mut check = db.prepare("PRAGMA integrity_check(100000)").unwrap();
    let said = check.query_map([], |r| r.get(0)).unwrap();
    said.map(|said| said.unwrap_or_else(|e: rusqlite::Error| e.to_string()))
        .collect()
}
fn packs(damaged: &Damaged) -> usize {
    let all = fs::read_dir(damaged.file().parent().unwrap()).unwrap();
    let names = all.map(|entry| entry.unwrap().file_name());
    let packs = names.filter(|name| name.to_string_lossy().ends_with(".pack"));
    packs.count()
}
/// A repository that was just opened knows nothing of earlier refusals.
#[test]
fn a_compaction_never_makes_a_damaged_file_worse() {
    let damaged = Damaged::of(NAMES.len(), TICKS);
    let trees = TREES
        .into_iter()
        .chain(["knotrail_log", "knotrail_session"]);
    let (mut refused, mut wrong) = (0, vec![]);
    for tree in trees {
        let damages = [damaged.foreign(tree), damaged.damages(tree)];
        for damages in damages {
            let step = damages.len().div_ceil(EACH).max(1);
            for damage in damages.into_iter().step_by(step) {
                damaged.damage(damage);
                let Ok(mut repo) = Repository::open(&damaged.file(), Durability::System) else {
                    continue;
                };
                let file = damaged.file();
                let (before, made) = (check(&file), packs(&damaged));
                let bytes = fs::read(&file).unwrap();
                let compacted = repo.compact(&damaged.store, &[], 1 << 20);
                drop(repo);
                let after = check(&file);
                let is_right = match &compacted {
                    Err(Failure::File(_)) => {
                        before != ["ok"]
                            && packs(&damaged) == made
                            && fs::read(&file).unwrap() == bytes
                    }
                    Ok(_) => before == ["ok"] && after == before,
                    Err(_) => false,
                };
                if !is_right {
                    wrong.push(format!("{tree} {damage:?}: {compacted:?}, {after:?}"));
                }
                refused += usize::from(compacted.is_err());
            }
        }
    }
    println!("{refused} refused");
    assert!(refused > 0 && wrong.is_empty(), "{wrong:#?}");
}
/// The refusal does not stand in the way of the repair that it names.
#[test]
fn damaged_results_are_forgotten_before_a_compaction() {
    let damaged = Damaged::new();
    for tree in ["knotrail_placed", "knotrail_tick"] {
        let (one, other) = damaged.pairs(tree)[0];
        damaged.exchange(one, other);
        let (mut repo, sessions) = shelf(&damaged.file());
        for _ in 0..2 {
            let refused = repo.compact(&damaged.store, &[], 1 << 20);
            assert!(matches!(refused, Err(Failure::File(_))), "{refused:?}");
        }
        sessions.forget_results(&mut repo).unwrap();
        repo.compact(&damaged.store, &[], 1 << 20).unwrap();
        drop((repo, sessions));
        assert_eq!(check(&damaged.file()), ["ok"]);
        assert!(damaged.told(NAMES[0]) == Some(damaged.right(0, &[])));
    }
}
