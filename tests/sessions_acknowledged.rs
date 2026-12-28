#![cfg(all(feature = "compute", feature = "sqlite"))]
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

use damaged::{open, shelf, Act, Damaged, NAMES};
use saved::LIMITS;
use std::env;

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
    let (mut saved, mut refused, mut unreadable) = (0, 0, 0);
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
                        // It was damaged further back before, and is refused for that.
                        true if was.is_none() && told.is_none() => {
                            unreadable += 1;
                            true
                        }
                        true => told.as_ref() == Some(&right[other]),
                        false => told == *was,
                    };
                    if !is_right {
                        let how = (name, is_in_memory, is_saved, NAMES[other]);
                        lost.push(format!("{order:?} {how:?}: {}", told.is_some()));
                    }
                }
            }
        }
    }
    println!("{tree}: {saved} saved, {refused} refused, {unreadable} damaged before");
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
