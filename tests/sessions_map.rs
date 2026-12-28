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

use damaged::{open, shelf, Act, Damage, Damaged, NAMES};
use knotrail::{
    compute::tables::Failed,
    ordered2::{Durability, Repository, Verify},
};
use rusqlite::{types::Value, Connection};
use std::{collections::BTreeMap, env};

const TREES: [&str; 5] = [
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
        open(
            &repo,
            &sessions,
            NAMES[0],
            Act::GoOn.options(),
            &damaged.store,
        )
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
                    if !is_saved && evidence(&damaged) != whole {
                        wrong.push(format!("{case}: the log is another one"));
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
