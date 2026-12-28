#![cfg(all(feature = "compute", feature = "sqlite"))]
//! The rows of a page can come to lie in another order, and SQLite says nothing. It
//! then searches past rows that are there, and numbers a new one like an old one.
//! No write makes such a repository worse, and a backup of it is in order again.
#[path = "stored/named.rs"]
mod named;
#[allow(dead_code)]
mod saved;
mod stored;

use knotrail::{ordered2::*, Pin};
use named::*;
use rusqlite::Connection;
use std::{collections::BTreeSet, fs, path::Path};
use stored::*;

const SEGMENTS: &str = "knotrail_segment";
const PARTS: &str = "knotrail_part";
/// So many segments of one part each are on the one page of either table.
const ROWS: usize = 5;
/// The eleventh publication joins sixteen, and the 26th joins again.
const MORE: usize = 27;

/// A pack, five small segments, notes and a saved session.
struct Table {
    desk: Desk,
    /// Every commit that is there.
    pins: Vec<Pin>,
    /// What can be published on top, each on the one before.
    more: Vec<Commit>,
    store: Store<'static>,
}
impl Table {
    /// The last commits can be so many pages long.
    fn new(name: &str, pages: usize) -> Self {
        let desk = Desk::new(name);
        let mut repo = desk.open();
        let mut store = repo.load(Verify::Now).unwrap();
        repo.compact(&store, &[], LIMIT).unwrap();
        let mut pins: Vec<Pin> = heads(&repo).into_values().collect();
        // A graph of its own, since each commit of a large one fills a page.
        let mut tip: Option<Pin> = None;
        let mut next = |n: i64, pages: usize| {
            let parents: Vec<Pin> = tip.into_iter().collect();
            let long = vec![n as u8; 4096 * pages];
            let long = [("long", Value::Bytes(&long))];
            let edit = match pages {
                0 => put(1, n),
                _ => Edit::PutNode(1, Body::new("Op", 1, &long).unwrap()),
            };
            let next = commit(&store, &parents, &[edit]).unwrap();
            tip = Some(next.clone().admit(&mut store).unwrap());
            next
        };
        for n in 0..ROWS {
            let next = next(n as i64, pages);
            repo.publish(SMALL, &next, &[]).unwrap();
            pins.push(next.pin());
        }
        let more = (0..MORE).map(|n| next(100 + n as i64, 0)).collect();
        drop(repo);
        let table = Self {
            desk,
            pins,
            more,
            store,
        };
        let count = |name| rows(&table.desk.scratch.file(), name).len();
        assert_eq!((count(SEGMENTS), count(PARTS) > ROWS), (ROWS, pages > 0));
        table
    }
    /// The same files with the rows of a table in another order.
    fn disordered(&self, table: &str, order: &[usize]) -> Scratch {
        let copy = self.desk.scratch.copy("order");
        reorder(&copy.file(), table, order);
        copy
    }
}
const SMALL: &str = "small";

/// The numbers of the rows, as they lie there.
fn rows(file: &Path, table: &str) -> Vec<i64> {
    let db = Connection::open(file).unwrap();
    let mut stmt = db
        .prepare(&format!("SELECT rowid FROM {table} NOT INDEXED"))
        .unwrap();
    let rows = stmt.query_map([], |r| r.get(0)).unwrap();
    rows.map(Result::unwrap).collect()
}
fn orders(left: &[usize]) -> Vec<Vec<usize>> {
    if left.is_empty() {
        return vec![vec![]];
    }
    let first = |&one: &usize| {
        let rest: Vec<usize> = left.iter().copied().filter(|other| *other != one).collect();
        let rests = orders(&rest).into_iter();
        rests.map(move |rest| [vec![one], rest].concat())
    };
    left.iter().flat_map(first).collect()
}
fn all_orders() -> Vec<Vec<usize>> {
    orders(&(0..ROWS).collect::<Vec<_>>())
}
/// Which of these commits load with everything before them, read from the file in
/// both ways by somebody who opens it anew.
fn loads(file: &Path, pins: &[Pin]) -> BTreeSet<(bool, Pin)> {
    let repo = quick(file).unwrap();
    let mut out = BTreeSet::new();
    for verify in [Verify::Now, Verify::OnRead] {
        let Ok(store) = repo.load(verify) else {
            continue;
        };
        let whole = |pin: &&Pin| verify_history(&store, **pin, LIMIT).is_ok();
        out.extend(
            pins.iter()
                .filter(whole)
                .map(|pin| (verify == Verify::Now, *pin)),
        );
    }
    out
}
fn all(pins: &[Pin]) -> BTreeSet<(bool, Pin)> {
    let both = |pin: &Pin| [(false, *pin), (true, *pin)];
    pins.iter().flat_map(both).collect()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Act {
    Publish,
    Packed,
    /// Often enough to join twice.
    Join,
    Compact,
    /// Then again on top, since a compaction leaves the tables to the next one.
    CompactAndGoOn,
}
const ACTS: [Act; 5] = [
    Act::Publish,
    Act::Packed,
    Act::Join,
    Act::Compact,
    Act::CompactAndGoOn,
];
impl Table {
    /// Which commits were acknowledged, and what then came in between.
    fn act(&self, repo: &mut Repository, act: Act) -> (Vec<Pin>, Result<(), Failure>) {
        let mut said = vec![];
        let mut run = || {
            if matches!(act, Act::Compact | Act::CompactAndGoOn) {
                repo.compact(&self.store, &self.pins, LIMIT)?;
            }
            let count = match act {
                Act::Compact => 0,
                Act::Publish | Act::Packed => 1,
                Act::Join | Act::CompactAndGoOn => MORE,
            };
            for next in &self.more[..count] {
                said.push(match act {
                    Act::Packed => repo.publish_packed(SMALL, next, &[])?,
                    _ => repo.publish(SMALL, next, &[])?,
                });
            }
            Ok(())
        };
        let out = run();
        (said, out)
    }
    /// Damage the file and write to it, opened before and after that. Whatever loaded
    /// still does, and what is acknowledged loads too if what it rests on did.
    fn check(&self, at: &str, damage: &dyn Fn(&Path)) -> usize {
        let mut refused = 0;
        for (act, is_open) in ACTS.into_iter().flat_map(|act| [(act, true), (act, false)]) {
            let at = format!("{at} {act:?}, open before: {is_open}");
            let copy = self.desk.scratch.copy("order-act");
            let file = copy.file();
            let open = is_open.then(|| quick(&file).unwrap());
            damage(&file);
            let was = (fs::read(&file).unwrap(), names(&copy.0));
            let mut repo = open.unwrap_or_else(|| quick(&file).unwrap());
            let (said, out) = self.act(&mut repo, act);
            drop(repo);
            let is_refused = out.is_err();
            if is_refused {
                assert_eq!(damaged(out), Damage::Segments, "{at}");
                refused += 1;
            }
            if is_refused && said.is_empty() {
                assert!(was == (fs::read(&file).unwrap(), names(&copy.0)), "{at}");
                continue;
            }
            let damaged = self.desk.scratch.copy("order-before");
            damage(&damaged.file());
            let before = loads(&damaged.file(), &self.pins);
            let after = loads(&file, &[&self.pins[..], &said].concat());
            assert!(after.is_superset(&before), "{at}: a commit is lost");
            let is_new = after.is_superset(&all(&said));
            let is_whole = before == all(&self.pins);
            assert!(is_new || !is_whole, "{at}: a new one is not there");
            // Whoever could read everything is not told only later.
            assert!(!(is_refused && is_whole), "{at}");
        }
        refused
    }
    /// Each other order is refused before anything is changed.
    fn check_orders(&self, table: &str) {
        for order in all_orders() {
            let at = format!("{table} {order:?}");
            let refused = self.check(&at, &|file| reorder(file, table, &order));
            let expected = if order.is_sorted() { 0 } else { 2 * ACTS.len() };
            assert_eq!(refused, expected, "{at}");
        }
    }
    /// The way out for such a file: what a backup of it holds.
    fn check_backup(&self, at: &str, damage: &dyn Fn(&Path)) {
        let copy = self.desk.scratch.copy("order-backup");
        damage(&copy.file());
        let was = fs::read(copy.file()).unwrap();
        let to = backup_in(&copy.0);
        let repo = quick(&copy.file()).unwrap();
        let mut new = repo.backup(&to).unwrap();
        let there = [heads(&repo), heads(&new)];
        assert_eq!(there[0], there[1], "{at}");
        assert_eq!(repo.notes(WHY).unwrap(), new.notes(WHY).unwrap(), "{at}");
        let [old_row, new_row] = [(&repo, copy.file()), (&new, to.clone())]
            .map(|(repo, file)| look(repo, &file, PUPIL).unwrap().unwrap());
        assert_eq!(old_row, new_row, "{at}");
        drop(repo);
        assert!(was == fs::read(copy.file()).unwrap(), "{at}");
        assert_eq!(loads(&to, &self.pins), all(&self.pins), "{at}");
        let (said, out) = self.act(&mut new, Act::Join);
        out.unwrap();
        drop(new);
        let pins = [&self.pins[..], &said].concat();
        assert_eq!(loads(&to, &pins), all(&pins), "{at}");
        for table in [SEGMENTS, PARTS] {
            let rows = rows(&to, table);
            assert!(rows.windows(2).all(|two| two[0] < two[1]), "{at}: {rows:?}");
        }
    }
}
fn names(dir: &Path) -> BTreeSet<String> {
    let names = fs::read_dir(dir).unwrap();
    let names = names.map(|entry| entry.unwrap().file_name().into_string().unwrap());
    names.filter(|name| name.ends_with(".pack")).collect()
}

#[test]
fn no_write_makes_segments_worse_that_are_out_of_order() {
    Table::new("order-segments", 0).check_orders(SEGMENTS);
}
#[test]
fn no_write_makes_parts_worse_that_are_out_of_order() {
    Table::new("order-parts", 0).check_orders(PARTS);
}
/// Also if nothing loaded before because the parts are out of order. The file that was
/// copied stays as it is.
#[test]
fn a_backup_is_in_order_and_has_everything() {
    let table = Table::new("order-backup", 0);
    let step = amount(5, 1) as usize;
    for order in all_orders().into_iter().step_by(step) {
        for name in [SEGMENTS, PARTS] {
            let damage = |file: &Path| reorder(file, name, &order);
            table.check_backup(&format!("{name} {order:?}"), &damage);
        }
    }
    // Two segments with one number. Development versions of v0.9 could write that.
    let twins = |file: &Path| {
        renumber(file, SEGMENTS, ROWS - 2, ROWS as u8);
        assert_eq!(rows(file, SEGMENTS), [1, 2, 3, 5, 5]);
    };
    table.check_backup("twins", &twins);
    assert_eq!(table.check("twins", &twins), 2 * ACTS.len());
}
/// Without the sessions, and with the commits that a branch reaches.
#[test]
fn restoring_what_was_loaded_makes_a_repository_in_order() {
    let table = Table::new("order-restore", 0);
    let copy = table.disordered(SEGMENTS, &[4, 1, 3, 0, 2]);
    let repo = quick(&copy.file()).unwrap();
    let store = repo.load(Verify::Now).unwrap();
    let (new, branches) = (copy.0.join("new"), repo.branches().unwrap());
    Repository::restore(&new, &store, &branches, &[], LIMIT).unwrap();
    assert_eq!(loads(&new, &table.pins), all(&table.pins));
    let (said, out) = table.act(&mut quick(&new).unwrap(), Act::Join);
    out.unwrap();
    assert_eq!(loads(&new, &said), all(&said));
}
/// Whole pages have changed places below the page above them. A look over everything
/// takes them in that order, and a search goes to the wrong one.
#[test]
fn no_write_makes_parts_worse_whose_pages_are_exchanged() {
    let table = Table::new("order-pages", 6);
    let pages = children(&table.desk.scratch.file(), PARTS);
    assert!(pages > 20, "{pages}");
    let pairs = (0..pages).flat_map(|i| (i + 1..pages).map(move |j| (i, j)));
    let step = amount(61, 1) as usize;
    let mut refused = 0;
    for pair in pairs.step_by(step) {
        let damage = |file: &Path| exchange_children(file, PARTS, pair);
        refused += table.check(&format!("{pair:?}"), &damage);
        table.check_backup(&format!("{pair:?}"), &damage);
    }
    assert!(refused > 0);
}
/// Nothing with this name, no pack and nothing unfinished.
fn nothing_left(file: &Path) -> bool {
    let stem = file.file_name().unwrap().to_str().unwrap();
    let names = fs::read_dir(file.parent().unwrap()).unwrap();
    let mut names = names.map(|entry| entry.unwrap().file_name().into_string().unwrap());
    !names.any(|name| name.starts_with(stem))
}
/// One page is named twice and another one nowhere, as after a flipped bit. What it held
/// is lost, so no backup is made. Whatever loaded still does.
#[test]
fn no_backup_is_made_with_a_page_that_is_there_twice() {
    let table = Table::new("order-twice", 6);
    let pages = children(&table.desk.scratch.file(), PARTS);
    let step = amount(3, 1) as usize;
    let pairs = (1..pages).step_by(step);
    for pair in pairs.flat_map(|i| [(i - 1, i), (i, i - 1)]) {
        let copy = table.desk.scratch.copy("order-twice-act");
        double_child(&copy.file(), PARTS, pair);
        let was = fs::read(copy.file()).unwrap();
        let to = backup_in(&copy.0);
        let out = quick(&copy.file()).unwrap().backup(&to);
        assert_eq!(damaged(out), Damage::Segments, "{pair:?}");
        assert!(nothing_left(&to), "{pair:?}");
        assert!(was == fs::read(copy.file()).unwrap(), "{pair:?}");
    }
}
/// Rows that were moved are read back as a whole. If a byte is wrong as well, or a pack,
/// there is no backup and nothing is left of it.
#[test]
fn a_backup_that_was_put_in_order_is_whole_or_not_there() {
    let table = Table::new("order-whole", 0);
    let part = |file: &Path| {
        let db = Connection::open(file).unwrap();
        // The last bytes of a segment are those of an object.
        let sql = "UPDATE knotrail_part SET data=
            CAST(substr(data,1,length(data)-16)||x'ff'||substr(data,length(data)-14) AS BLOB)
            WHERE part=3";
        assert_eq!(db.execute(sql, []).unwrap(), 1);
    };
    let pack = |file: &Path| {
        let pack = quick(file).unwrap().packs().unwrap().remove(0).path;
        let mut bytes = fs::read(&pack).unwrap();
        let middle = bytes.len() / 2;
        bytes[middle] ^= 1;
        fs::write(&pack, bytes).unwrap();
    };
    for (at, damage) in [("part", &part as &dyn Fn(&Path)), ("pack", &pack)] {
        let copy = table.desk.scratch.copy("order-whole-act");
        let file = copy.file();
        damage(&file);
        reorder(&file, SEGMENTS, &[0, 1, 4, 3, 2]);
        let was = (fs::read(&file).unwrap(), names(&copy.0));
        let to = backup_in(&copy.0);
        let out = quick(&file).unwrap().backup(&to);
        assert_eq!(damaged(out), Damage::Segments, "{at}");
        assert!(nothing_left(&to), "{at}");
        assert!(was == (fs::read(&file).unwrap(), names(&copy.0)), "{at}");
    }
}
/// Every commit loads, and whoever checks is told all the same.
#[test]
fn a_check_names_segments_that_are_out_of_order() {
    let table = Table::new("order-check", 0);
    for name in [SEGMENTS, PARTS] {
        for order in all_orders().into_iter().step_by(7) {
            let copy = table.disordered(name, &order);
            let repo = quick(&copy.file()).unwrap();
            let out = repo.check_heads(&table.store, LIMIT);
            match order.is_sorted() {
                true => out.unwrap(),
                false => assert_eq!(damaged(out), Damage::Segments, "{name} {order:?}"),
            }
        }
    }
}
/// A branch is moved by its own row alone. If that is acknowledged, the rest of the list
/// can be out of order and refused as before, and the move is in it once it is sorted.
#[test]
fn a_moved_branch_is_there_once_the_list_is_in_order() {
    const HEADS: &str = "knotrail_head";
    const SORT: &str = "CREATE TEMP TABLE sorted AS SELECT * FROM knotrail_head ORDER BY +branch;
         DELETE FROM knotrail_head;
         INSERT INTO knotrail_head SELECT * FROM sorted ORDER BY rowid";
    let desk = Desk::new("order-heads");
    let mut repo = desk.open();
    for name in ["a", "z"] {
        repo.branch(name, MAIN).unwrap();
    }
    drop(repo);
    let (mut moved, next) = (0, &desk.sample.next);
    for order in all_orders() {
        let copy = desk.scratch.copy("order-heads-act");
        let file = copy.file();
        reorder(&file, HEADS, &order);
        let mut repo = quick(&file).unwrap();
        let out = repo.publish(MAIN, next, &[]);
        assert_eq!(repo.branches().is_ok(), order.is_sorted(), "{order:?}");
        drop(repo);
        let is_moved = out.is_ok();
        if !is_moved {
            assert_eq!(damaged(out), Damage::Branches, "{order:?}");
        }
        Connection::open(&file)
            .unwrap()
            .execute_batch(SORT)
            .unwrap();
        let tip = quick(&file).unwrap().head(MAIN).unwrap().unwrap();
        assert_eq!(tip == next.pin(), is_moved, "{order:?}");
        moved += u32::from(is_moved);
    }
    assert!(moved > 1);
}
/// A note gets the number after the last one, or none. So the list can be put in order
/// after everything that was acknowledged. Publishing without notes goes on beside it.
#[test]
fn a_new_note_never_takes_the_number_of_another() {
    const NOTES: &str = "knotrail_note";
    const SORT: &str = "CREATE TEMP TABLE sorted AS SELECT * FROM knotrail_note ORDER BY +sequence;
         DELETE FROM knotrail_note;
         INSERT INTO knotrail_note SELECT * FROM sorted ORDER BY rowid";
    let desk = Desk::new("order-notes");
    let more = ["four", "five"].map(|text| note(WHY, text));
    desk.open().add_notes(&more).unwrap();
    let expected = desk.open().notes(WHY).unwrap();
    assert_eq!(rows(&desk.scratch.file(), NOTES).len(), ROWS);
    let (next, new) = (&desk.sample.next, note(WHY, "new"));
    let mut added = 0;
    for order in all_orders() {
        for is_publishing in [false, true] {
            let copy = desk.scratch.copy("order-notes-act");
            let file = copy.file();
            reorder(&file, NOTES, &order);
            let was = fs::read(&file).unwrap();
            let mut repo = quick(&file).unwrap();
            let notes = [new.clone()];
            let out = match is_publishing {
                true => repo.publish(MAIN, next, &notes).map(drop),
                false => repo.add_notes(&notes),
            };
            drop(repo);
            let is_added = out.is_ok();
            assert_eq!(is_added, order[ROWS - 1] == ROWS - 1, "{order:?}");
            if !is_added {
                assert_eq!(damaged(out), Damage::Notes, "{order:?}");
                assert!(was == fs::read(&file).unwrap(), "{order:?}");
            }
            let mut repo = quick(&file).unwrap();
            if !(is_added && is_publishing) {
                repo.publish(MAIN, next, &[]).unwrap();
            }
            assert_eq!(repo.head(MAIN).unwrap(), Some(next.pin()), "{order:?}");
            assert_eq!(repo.notes(WHY).is_ok(), order.is_sorted(), "{order:?}");
            drop(repo);
            Connection::open(&file)
                .unwrap()
                .execute_batch(SORT)
                .unwrap();
            let mut all = expected.clone();
            all.extend(is_added.then(|| b"new".to_vec()));
            assert_eq!(quick(&file).unwrap().notes(WHY).unwrap(), all, "{order:?}");
            added += u32::from(is_added);
        }
    }
    assert_eq!(added, 2 * 24);
}
