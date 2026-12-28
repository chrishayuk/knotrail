#![cfg(all(unix, feature = "compute", feature = "sqlite"))]
//! SQLite says that a row was written also if it is out of reach for every search. The
//! rows of a page are put in every order, and what a save acknowledged is there.
#[allow(dead_code)]
#[path = "saved/damaged.rs"]
mod damaged;
#[path = "saved/desk.rs"]
mod desk;
#[allow(dead_code)]
mod saved;
#[path = "saved/scratch.rs"]
mod scratch;

use damaged::{answers, open, shelf, Act, Damage, Damaged, NAMES, PAGE};
use knotrail::compute::tables::Failed;
use rusqlite::Connection;
use saved::LIMITS;
use std::{env, fs, os::unix::fs::FileExt};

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
/// Save a session that was opened before the damage or after it.
fn acknowledged(tree: &str, names: usize, ticks: u64, rows: usize) {
    let damaged = Damaged::of(names, ticks);
    let pages = damaged.pages(tree);
    assert_eq!((pages.len(), pages[0].len()), (1, rows));
    let act = Act::GoOn;
    let right: Vec<_> = (0..names).map(|n| damaged.right(n, &[act])).collect();
    let (mut saved, mut refused) = (0, 0);
    let mut lost = vec![];
    // All of them take minutes.
    let step = match env::var_os("KNOTRAIL_LONG") {
        Some(_) => 1,
        None => 7,
    };
    let orders = orders((0..rows).collect());
    let step = if orders.len() < 100 { 1 } else { step };
    for order in orders.into_iter().step_by(step) {
        damaged.reorder(&pages[0], &order);
        let before: Vec<_> = (0..names).map(|n| damaged.told(NAMES[n])).collect();
        for (number, name) in NAMES.iter().enumerate().take(names) {
            for is_in_memory in [false, true] {
                if !is_in_memory && before[number].is_none() {
                    refused += 1;
                    continue;
                }
                damaged.exchange(0, 0);
                if !is_in_memory {
                    damaged.reorder(&pages[0], &order);
                }
                let mut s = {
                    let (repo, sessions) = shelf(&damaged.file());
                    open(&repo, &sessions, name, LIMITS, &damaged.store)
                };
                damaged.reorder(&pages[0], &order);
                let is_saved = {
                    let (mut repo, sessions) = shelf(&damaged.file());
                    act.run(&mut s, &damaged.graph());
                    sessions.save(&mut repo, name, &mut s).is_ok()
                };
                match is_saved {
                    true => saved += 1,
                    false => refused += 1,
                }
                for (other, was) in before.iter().enumerate() {
                    let told = damaged.told(NAMES[other]);
                    let is_right = match is_saved && other == number {
                        true => told.as_ref() == Some(&right[other]),
                        false => told == *was,
                    };
                    if !is_right {
                        let how = (name, is_in_memory, is_saved, NAMES[other]);
                        lost.push(format!("{order:?} {how:?}: {}", told.is_some()));
                    }
                }
                if is_in_memory && !is_saved {
                    // The session still has all that it was told.
                    let told = answers(&mut s, &damaged.graph());
                    if told != right[number] {
                        lost.push(format!("{order:?} {name}: the one in memory"));
                    }
                }
            }
        }
    }
    println!("{tree}: {saved} saved, {refused} refused");
    assert!(
        lost.is_empty(),
        "{}: {:?}",
        lost.len(),
        &lost[..lost.len().min(3)]
    );
    assert!(saved > 0);
}
#[test]
fn entries_of_a_log_in_every_order() {
    acknowledged("knotrail_log", 2, 2, 6);
}
#[test]
fn ticks_in_every_order() {
    acknowledged("knotrail_tick", 2, 3, 6);
}
#[test]
fn sessions_in_every_order() {
    acknowledged("knotrail_session", 3, 2, 3);
}
/// The pages of a log that a connection read stay in its memory. What happens to the file
/// below them meanwhile is noticed by whoever reads the file.
#[test]
fn a_page_in_memory_hides_what_happened_to_the_file() {
    let damaged = Damaged::of(2, 600);
    let g = damaged.graph();
    let pages = damaged.pages("knotrail_log");
    let oldest = "SELECT pageno FROM dbstat WHERE name='knotrail_log' AND pagetype='leaf'
         ORDER BY path LIMIT 1";
    let oldest = {
        let db = Connection::open(damaged.file()).unwrap();
        db.query_row(oldest, [], |r| r.get::<_, i64>(0)).unwrap() as usize
    };
    let rows = pages.iter().find(|rows| rows[0] / PAGE + 1 == oldest);
    let rows = rows.unwrap();
    let (mut repo, sessions) = shelf(&damaged.file());
    let mut s = open(&repo, &sessions, NAMES[0], LIMITS, &damaged.store);
    s.observe(&g, [(1, 7)]).unwrap();
    // This reads the whole log.
    sessions.save(&mut repo, NAMES[0], &mut s).unwrap();
    {
        // Two rows change places, and nobody tells SQLite.
        let file = fs::OpenOptions::new().write(true).open(damaged.file());
        let file = file.unwrap();
        for (to, from) in [(rows[3], rows[4]), (rows[4], rows[3])] {
            file.write_all_at(&damaged.whole[from..from + 2], to as u64)
                .unwrap();
        }
    }
    s.observe(&g, [(1, 8)]).unwrap();
    let is_saved = sessions.save(&mut repo, NAMES[0], &mut s).is_ok();
    let is_read = damaged.told(NAMES[0]).is_some();
    // Another connection reads the file.
    let (mut other, others) = shelf(&damaged.file());
    s.observe(&g, [(1, 9)]).unwrap();
    let is_saved_by_another = others.save(&mut other, NAMES[0], &mut s).is_ok();
    assert_eq!(
        (is_saved, is_read, is_saved_by_another),
        (true, false, false)
    );
}
/// Entries from earlier saves, one bit changed in each, behind a session that is in
/// memory and one that is opened then.
#[test]
fn a_changed_entry_is_found_by_the_next_save() {
    let damaged = Damaged::of(2, 4);
    let act = Act::GoOn;
    let g = damaged.graph();
    let right: Vec<_> = (0..2).map(|n| damaged.right(n, &[act])).collect();
    let mut refused = 0;
    for row in damaged.pages("knotrail_log").concat() {
        for (number, name) in NAMES.iter().enumerate().take(2) {
            damaged.exchange(0, 0);
            let mut s = {
                let (repo, sessions) = shelf(&damaged.file());
                open(&repo, &sessions, name, LIMITS, &damaged.store)
            };
            damaged.damage(Damage::Flip(row));
            let was = damaged.told(name);
            act.run(&mut s, &g);
            let saved = {
                let (mut repo, sessions) = shelf(&damaged.file());
                sessions.save(&mut repo, name, &mut s)
            };
            assert_eq!(saved.is_ok(), was.is_some(), "{row} {name}: {saved:?}");
            match saved {
                Ok(()) => assert_eq!(damaged.told(name).as_ref(), Some(&right[number])),
                Err(failed) => {
                    assert!(matches!(failed, Failed::Unread(_)), "{failed:?}");
                    refused += 1;
                }
            }
            // The one in memory still has all that it was told.
            assert_eq!(answers(&mut s, &g), right[number]);
        }
    }
    assert_eq!(refused, damaged.pages("knotrail_log").concat().len());
}
/// The row of a session from before the last save comes back, and it is whole. The log
/// goes on behind the end that it names, so whoever opens the session is refused.
#[test]
fn no_save_is_acknowledged_behind_an_older_row_of_the_session() {
    let damaged = Damaged::of(2, 4);
    let g = damaged.graph();
    let (mut repo, sessions) = shelf(&damaged.file());
    let mut early = open(&repo, &sessions, NAMES[0], LIMITS, &damaged.store);
    let mut late = open(&repo, &sessions, NAMES[0], LIMITS, &damaged.store);
    let db = Connection::open(damaged.file()).unwrap();
    db.execute_batch("CREATE TEMP TABLE older AS SELECT * FROM knotrail_session")
        .unwrap();
    Act::GoOn.run(&mut late, &g);
    sessions.save(&mut repo, NAMES[0], &mut late).unwrap();
    db.execute_batch(
        "DELETE FROM knotrail_session;
        INSERT INTO knotrail_session SELECT * FROM older;",
    )
    .unwrap();
    assert!(damaged.told(NAMES[0]).is_none());
    // With nothing new, and with one more tick.
    for _ in 0..2 {
        let saved = sessions.save(&mut repo, NAMES[0], &mut early);
        assert!(saved.is_err(), "acknowledged, and nobody can open it");
        Act::GoOn.run(&mut early, &g);
    }
}
