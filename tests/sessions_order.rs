#![cfg(all(feature = "compute", feature = "sqlite"))]
//! Rows that are out of order on their page. Each of them is whole, and so is their sum,
//! but SQLite does not find every one and says nothing. Whoever goes on then has every
//! answer of a session that never stopped.
#[allow(dead_code)]
#[path = "saved/damaged.rs"]
mod damaged;
#[path = "saved/desk.rs"]
mod desk;
#[allow(dead_code)]
mod saved;
#[path = "saved/scratch.rs"]
mod scratch;

use damaged::{open, shelf, Act, Damage, Damaged, NAMES};
use desk::{Desk, NAME, ROOMY};
use knotrail::{
    compute::{tables::Failed, Session},
    ordered2::{commit, Body, Edit, Graph, Store},
};
use saved::{Sums, LIMITS};
use std::fs;

/// The whole life after damage: go on, save, open somewhere else, go on once more and save.
/// Every session then says what one says that never stopped.
struct Life<'a> {
    damaged: &'a Damaged,
    act: Act,
    /// The session was opened before the damage and stays in memory.
    is_in_memory: bool,
}
impl Life<'_> {
    fn run(&self, damage: Damage, name: &str) -> Result<(), Failed> {
        let damaged = self.damaged;
        if !self.is_in_memory {
            damaged.damage(damage);
            damaged.go_on(name, self.act)?;
            return damaged.go_on(name, self.act);
        }
        damaged.exchange(0, 0);
        let mut s = {
            let (repo, sessions) = shelf(&damaged.file());
            open(&repo, &sessions, name, self.act.options(), &damaged.store)
        };
        damaged.damage(damage);
        let (mut repo, sessions) = shelf(&damaged.file());
        // The first can miss a row, and the second can remove what was out of order.
        for _ in 0..2 {
            self.act.run(&mut s, &damaged.graph());
            sessions.save(&mut repo, name, &mut s)?;
        }
        Ok(())
    }
}
/// Damage a tree in every way that is tried, live on with each session and compare all
/// three. What no save met is still there for the audit, and one call removes it.
fn survives(tree: &str) {
    let damaged = Damaged::new();
    let damages = damaged.damages(tree);
    damaged.exchange(0, 0);
    assert!(NAMES.iter().all(|name| damaged.audit(name).is_ok()));
    let (mut failures, mut cases, mut left) = (vec![], 0, 0);
    for (act, is_in_memory) in [
        (Act::GoOn, false),
        (Act::Doubt, false),
        (Act::GoOn, true),
        (Act::Doubt, true),
    ] {
        let life = Life {
            damaged: &damaged,
            act,
            is_in_memory,
        };
        let untouched = [0, 1, 2].map(|number| damaged.right(number, &[]));
        let right = [0, 1, 2].map(|number| damaged.right(number, &[act, act]));
        for damage in &damages {
            damaged.damage(*damage);
            let is_seen = NAMES.iter().any(|name| damaged.audit(name).is_err());
            for (number, name) in NAMES.iter().enumerate() {
                cases += 1;
                let case = format!("{tree}: {damage:?}, {name} {act:?} {is_in_memory}");
                if !is_seen {
                    failures.push(format!("{case}: not seen"));
                }
                if let Err(failed) = life.run(*damage, name) {
                    failures.push(format!("{case}: not saved, {failed}"));
                    continue;
                }
                let mut compare = |when| {
                    for (other, name) in NAMES.iter().enumerate() {
                        let right = if other == number { &right } else { &untouched };
                        if damaged.told(name).as_ref() != Some(&right[other]) {
                            failures.push(format!("{case}: {name} has another answer {when}"));
                        }
                    }
                };
                compare("after it");
                let met = damaged.audit(name);
                if let Err(Failed::Derived | Failed::Placed { .. }) = met {
                    left += 1;
                    damaged.forget();
                }
                // As the refusal says, opening and saving makes the rows again.
                if met.is_err() {
                    let (mut repo, sessions) = shelf(&damaged.file());
                    let mut s = open(&repo, &sessions, name, LIMITS, &damaged.store);
                    s.settle(&damaged.graph()).unwrap();
                    sessions.save(&mut repo, name, &mut s).unwrap();
                    compare("after the repair");
                }
                if let Err(failed) = damaged.audit(name) {
                    failures.push(format!("{case}: audit, {failed}"));
                }
            }
        }
    }
    let kinds = ["not seen", "not saved", "another answer", "audit"];
    let of = |kind| {
        let all = failures
            .iter()
            .filter(move |failure| failure.contains(kind));
        (kind, all.clone().count(), all.clone().next())
    };
    println!("{tree}: {cases} cases, {left} with something left for the repair");
    assert!(failures.is_empty(), "of {cases}: {:#?}", kinds.map(of));
}
#[test]
fn placed_rows_out_of_order_change_no_answer_and_block_no_save() {
    survives("knotrail_placed");
}
#[test]
fn an_index_of_placed_rows_out_of_order_changes_no_answer_and_blocks_no_save() {
    survives("knotrail_placed_until");
}
#[test]
fn results_out_of_order_change_no_answer_and_block_no_save() {
    survives("knotrail_result");
}
#[test]
fn an_index_of_results_out_of_order_changes_no_answer_and_blocks_no_save() {
    survives("sqlite_autoindex_knotrail_result_1");
}
#[test]
fn counts_out_of_order_change_no_answer_and_block_no_save() {
    survives("knotrail_derived");
}
#[test]
fn ticks_out_of_order_change_no_answer_and_block_no_save() {
    survives("knotrail_tick");
}
/// One occurrence, two ticks, and their rows exchanged.
#[test]
fn the_smallest_session_out_of_order_is_right() {
    let mut desk = Desk::new();
    let sessions = desk.sessions(ROOMY);
    let mut store = Store::new();
    let node = [Edit::PutNode(1, Body::new("Sum", 1, &[]).unwrap())];
    let tip = commit(&store, &[], &node).unwrap();
    desk.repo.publish("small", &tip, &[]).unwrap();
    let tip = tip.admit(&mut store).unwrap();
    let mut s = Session::new(Sums, &Graph::open(&store, tip).unwrap(), LIMITS).unwrap();
    for value in [10, 11] {
        s.observe(&Graph::open(&store, tip).unwrap(), [(1, value)])
            .unwrap();
    }
    sessions.save(&mut desk.repo, NAME, &mut s).unwrap();
    let right = [0, 1].map(|tick| s.value(tick, 1).copied());
    let Desk { scratch, repo, .. } = desk;
    drop((sessions, repo));
    let whole = fs::read(scratch.0.join("graph")).unwrap();
    let damaged = Damaged {
        scratch,
        store,
        tip,
        whole,
        ticks: 2,
    };
    let pairs = damaged.pairs("knotrail_placed");
    assert_eq!(pairs.len(), 1);
    damaged.exchange(pairs[0].0, pairs[0].1);
    let (repo, sessions) = shelf(&damaged.file());
    let mut s = open(&repo, &sessions, NAME, LIMITS, &damaged.store);
    s.settle(&damaged.graph()).unwrap();
    assert_eq!([0, 1].map(|tick| s.value(tick, 1).copied()), right);
}
/// The log has authority, and nothing puts it in order again. So it is refused, or
/// everything is there that somebody was told is saved.
#[test]
fn a_log_out_of_order_loses_nothing_that_was_acknowledged() {
    let damaged = Damaged::new();
    let (act, mut saved, mut refused) = (Act::GoOn, 0, 0);
    let right = [0, 1, 2].map(|number| damaged.right(number, &[act]));
    let untouched = [0, 1, 2].map(|number| damaged.right(number, &[]));
    for (i, j) in damaged.pairs("knotrail_log") {
        damaged.exchange(i, j);
        let before = NAMES.map(|name| damaged.told(name));
        for (number, name) in NAMES.iter().enumerate() {
            damaged.exchange(i, j);
            if before[number].is_none() {
                refused += 1;
                continue;
            }
            assert_eq!(before[number].as_ref(), Some(&untouched[number]));
            let is_saved = damaged.go_on(name, act).is_ok();
            let mut expected = before.clone();
            if is_saved {
                expected[number] = Some(right[number].clone());
                saved += 1;
            } else {
                refused += 1;
            }
            let case = format!("{i} and {j}, {name}: saved {is_saved}");
            assert!(NAMES.map(|name| damaged.told(name)) == expected, "{case}");
        }
    }
    println!("{saved} saved, {refused} refused");
    assert!(saved > 0 && refused > 0);
}
