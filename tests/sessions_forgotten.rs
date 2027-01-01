#![cfg(all(feature = "compute", feature = "sqlite"))]
//! Results that are gone, or damaged where no save meets it. The log and the graphs say
//! the same without them.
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
    compute::{tables::Failed, Sessions},
    ordered2::{Durability, Failure, Repository, Verify},
};
use rusqlite::{types::Value, Connection};
use saved::{Bytes, Sums, LIMITS};
use std::{fs, sync::Arc};

const DERIVED: [&str; 3] = ["knotrail_placed", "knotrail_result", "knotrail_derived"];

fn rows(damaged: &Damaged, sql: &str) -> Vec<Vec<Value>> {
    let db = Connection::open(damaged.file()).unwrap();
    let mut rows = db.prepare(sql).unwrap();
    let columns = rows.column_count();
    let row = |r: &rusqlite::Row<'_>| (0..columns).map(|i| r.get(i)).collect();
    let rows = rows.query_map([], row).unwrap();
    rows.map(Result::unwrap).collect()
}
fn derived(damaged: &Damaged) -> Vec<Vec<Value>> {
    let all = DERIVED.iter().flat_map(|table| {
        let sql = format!("SELECT * FROM {table} NOT INDEXED");
        rows(damaged, &sql)
    });
    all.collect()
}
/// Every row that can be made again is removed, and everything comes out as before.
#[test]
fn a_file_without_any_derived_row_says_the_same() {
    let damaged = Damaged::new();
    damaged.exchange(0, 0);
    let before = NAMES.map(|name| damaged.told(name));
    let db = Connection::open(damaged.file()).unwrap();
    for table in DERIVED.iter().chain(&["knotrail_tick"]) {
        assert!(db.execute(&format!("DELETE FROM {table}"), []).unwrap() > 0);
    }
    drop(db);
    assert!(NAMES.map(|name| damaged.told(name)) == before);
    for (number, name) in NAMES.iter().enumerate() {
        assert_eq!(before[number], Some(damaged.right(number, &[])));
        damaged.go_on(name, Act::GoOn).unwrap();
        let right = damaged.right(number, &[Act::GoOn]);
        assert_eq!(damaged.told(name), Some(right));
        damaged.audit(name).unwrap();
    }
}
/// Somebody else drops every result while a session is in memory that counts on its rows.
#[test]
fn a_session_in_memory_notices_that_its_rows_were_forgotten() {
    for act in [Act::GoOn, Act::Doubt] {
        for is_renewed in [false, true] {
            let damaged = Damaged::new();
            damaged.exchange(0, 0);
            let (mut repo, sessions) = shelf(&damaged.file());
            let mut s = open(&repo, &sessions, NAMES[0], act.options(), &damaged.store);
            act.run(&mut s, &damaged.graph());
            sessions.save(&mut repo, NAMES[0], &mut s).unwrap();
            damaged.forget();
            assert!(derived(&damaged).is_empty());
            if is_renewed {
                damaged.go_on(NAMES[1], Act::GoOn).unwrap();
            }
            act.run(&mut s, &damaged.graph());
            sessions.save(&mut repo, NAMES[0], &mut s).unwrap();
            let right = damaged.right(0, &[act, act]);
            assert_eq!(damaged.told(NAMES[0]).as_ref(), Some(&right));
            assert!(answers(&mut s, &damaged.graph()) == right);
            NAMES.iter().for_each(|name| damaged.audit(name).unwrap());
            // Everything that holds has a row again, so opening runs nothing.
            sessions.save(&mut repo, NAMES[0], &mut s).unwrap();
            let mut again = open(&repo, &sessions, NAMES[0], LIMITS, &damaged.store);
            again.settle(&damaged.graph()).unwrap();
            assert_eq!(again.spent().physical.operations, 0);
        }
    }
}
/// Damage that no save meets stays in the file. It never changes an answer, not after many
/// saves, a compaction that is refused or a backup, and one call removes it.
#[test]
fn damage_that_nobody_meets_costs_time_only() {
    let damaged = Damaged::new();
    let mut left = 0;
    for tree in [
        "sqlite_autoindex_knotrail_result_1",
        "knotrail_result",
        "knotrail_placed",
    ] {
        for damage in damaged.damages(tree).into_iter().step_by(4) {
            damaged.damage(damage);
            let mut acts = [vec![], vec![], vec![]];
            for round in 0..8 {
                let number = round % 3;
                let act = [Act::GoOn, Act::Doubt][round / 3 % 2];
                damaged.go_on(NAMES[number], act).unwrap();
                acts[number].push(act);
                if round == 4 {
                    let (mut repo, _) = shelf(&damaged.file());
                    let compacted = repo.compact(&damaged.store, &[damaged.tip], 9);
                    let is_known = matches!(compacted, Ok(_) | Err(Failure::File(_)));
                    assert!(is_known, "{compacted:?}");
                }
            }
            let right = [0, 1, 2].map(|number| Some(damaged.right(number, &acts[number])));
            assert!(
                NAMES.map(|name| damaged.told(name)) == right,
                "{tree} {damage:?}"
            );
            let to = damaged.scratch.0.join("copy");
            let (repo, _) = shelf(&damaged.file());
            let mut copy = repo.backup(&to).unwrap();
            let store = copy.load(Verify::Now).unwrap();
            let sessions = Arc::new(Sessions::of(&mut copy, Bytes, desk::ROOMY).unwrap());
            for (name, right) in NAMES.iter().zip(&right) {
                let s = sessions.open(&copy, name, Sums, &store, LIMITS);
                let told = answers(&mut s.unwrap().unwrap(), &damaged.graph());
                assert!(Some(&told) == right.as_ref(), "{tree} {damage:?}, a backup");
            }
            drop((sessions, store, copy, repo));
            for entry in fs::read_dir(&damaged.scratch.0).unwrap() {
                let path = entry.unwrap().path();
                if path
                    .file_name()
                    .unwrap()
                    .to_str()
                    .unwrap()
                    .starts_with("copy")
                {
                    fs::remove_file(path).unwrap();
                }
            }
            if let Err(failed) = damaged.audit(NAMES[0]) {
                left += 1;
                assert!(failed.to_string().contains("forget_results"), "{failed}");
                damaged.forget();
                for (number, name) in NAMES.iter().enumerate() {
                    let (mut repo, sessions) = shelf(&damaged.file());
                    let mut s = open(&repo, &sessions, name, LIMITS, &damaged.store);
                    assert!(Some(answers(&mut s, &damaged.graph())) == right[number]);
                    sessions.save(&mut repo, name, &mut s).unwrap();
                    damaged.audit(name).unwrap();
                }
                assert!(NAMES.map(|name| damaged.told(name)) == right);
            }
        }
    }
    assert!(left > 0);
}
/// An index that does not find what is there lets the same result be stored again. The
/// limit covers each of them.
#[test]
fn results_that_are_not_found_stay_below_the_limit() {
    let damaged = Damaged::new();
    let pages = damaged.pages("sqlite_autoindex_knotrail_result_1");
    let last = |rows: &Vec<usize>| (rows[0], rows[rows.len() - 1]);
    let (first, end) = last(&pages[pages.len() - 1]);
    damaged.exchange(first, end);
    const ROOM: u64 = 6000;
    let (mut sizes, mut kept) = (vec![], 0);
    for round in 0..60 {
        let mut repo = Repository::open(&damaged.file(), Durability::System).unwrap();
        let sessions = Arc::new(Sessions::of(&mut repo, Bytes, ROOM).unwrap());
        let name = NAMES[round % 3];
        let mut s = open(&repo, &sessions, name, LIMITS, &damaged.store);
        let value = Some(round as u64 % 5);
        s.intervene(&damaged.graph(), 0, 1, value).unwrap();
        sessions.save(&mut repo, name, &mut s).unwrap();
        assert!(sessions.held(&repo).unwrap() <= ROOM);
        let count =
            "SELECT 121*count(*)+coalesce(sum(length(value)),0) FROM knotrail_result NOT INDEXED";
        let Value::Integer(bytes) = rows(&damaged, count)[0][0] else {
            panic!();
        };
        assert!(bytes as u64 <= ROOM, "{bytes}");
        kept += u32::from(bytes > 0);
        sizes.push(fs::metadata(damaged.file()).unwrap().len());
    }
    println!("{kept} rounds with results");
    assert!(kept > 40, "{kept}");
    // Room that is given back is used again. The rest is the log.
    assert!(sizes[59] - sizes[29] <= 30 * 1000, "{sizes:?}");
}
/// The log, the ticks and the names have authority or have nothing to do with results.
/// Whatever is wrong there, no result of anybody is dropped for it.
#[test]
fn damage_elsewhere_drops_no_result() {
    let damaged = Damaged::new();
    damaged.exchange(0, 0);
    let whole = derived(&damaged);
    let others = |number: usize| {
        let sql = "SELECT * FROM knotrail_placed NOT INDEXED WHERE +session<>";
        rows(&damaged, &format!("{sql}{}", number + 1))
    };
    let before = [0, 1, 2].map(others);
    assert!(before.iter().all(|rows| !rows.is_empty()));
    let (mut refused, mut saved) = (0, 0);
    for tree in [
        "knotrail_log",
        "knotrail_tick",
        "knotrail_session",
        "sqlite_autoindex_knotrail_session_1",
    ] {
        let mut damages = damaged.damages(tree);
        for rows in damaged.pages(tree) {
            damages.push(Damage::Break(rows[0] / damaged::PAGE * damaged::PAGE));
        }
        for damage in damages {
            for (number, name) in NAMES.iter().enumerate() {
                // Opened before, so that a save meets it.
                damaged.exchange(0, 0);
                let mut s = {
                    let (repo, sessions) = shelf(&damaged.file());
                    open(&repo, &sessions, name, LIMITS, &damaged.store)
                };
                damaged.damage(damage);
                Act::GoOn.run(&mut s, &damaged.graph());
                let case = format!("{tree} {damage:?} {name}");
                let Ok(mut repo) = Repository::open(&damaged.file(), Durability::System) else {
                    refused += 1;
                    continue;
                };
                let Ok(sessions) = Sessions::of(&mut repo, Bytes, desk::ROOMY) else {
                    refused += 1;
                    continue;
                };
                match sessions.save(&mut repo, name, &mut s) {
                    Ok(()) => {
                        saved += 1;
                        assert!(others(number) == before[number], "{case}");
                    }
                    Err(failed) => {
                        refused += 1;
                        assert!(!matches!(failed, Failed::Derived), "{case}");
                        assert!(derived(&damaged) == whole, "{case}: {failed}");
                    }
                }
            }
        }
    }
    println!("{saved} saved, {refused} refused");
    assert!(saved > 0 && refused > 0);
}
