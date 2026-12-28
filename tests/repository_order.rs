#![cfg(all(feature = "compute", feature = "sqlite"))]
//! The rows of a page can come to lie in another order, and SQLite says nothing. It
//! then searches past rows that are there, and numbers a new one like an old one.
//! No write makes such a repository worse, no backup hides it, and it can be recovered.
#[path = "stored/named.rs"]
mod named;
#[path = "random/xorshift.rs"]
mod random;
#[allow(dead_code)]
mod saved;
#[path = "stored/seal.rs"]
mod seal;
mod stored;

use knotrail::{
    compute::{
        tables::{self, Failed},
        Session, Sessions,
    },
    ordered2::*,
    Pin,
};
use named::*;
use random::Random;
use rusqlite::Connection;
use std::{collections::BTreeSet, fs, path::Path, sync::Arc};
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
/// By SQLite's check of the whole file, which comes before a compaction.
fn refused_whole<T: std::fmt::Debug>(out: Result<T, Failure>, at: &str) {
    assert!(matches!(out, Err(Failure::File(_))), "{at}: {out:?}");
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
                match act {
                    Act::Compact | Act::CompactAndGoOn => refused_whole(out, &at),
                    _ => assert_eq!(damaged(out), Damage::Segments, "{at}"),
                }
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
    /// The way out for such a file: a new one with everything, and the old one as it was.
    fn check_recovery(&self, at: &str, damage: &dyn Fn(&Path)) -> Recovered {
        let copy = self.desk.scratch.copy("order-recover");
        let file = copy.file();
        damage(&file);
        let was = (fs::read(&file).unwrap(), all_names(&copy.0));
        let dir = Scratch::new("order-recovered");
        let to = dir.file();
        let (mut new, recovered) = Repository::recover(&file, &to).unwrap();
        assert!(
            was == (fs::read(&file).unwrap(), all_names(&copy.0)),
            "{at}"
        );
        // A backup says the same, and does nothing.
        let repo = quick(&file).unwrap();
        let backup = backup_in(&copy.0);
        damaged(repo.backup(&backup));
        assert!(nothing_left(&backup), "{at}");
        assert_eq!(heads(&repo), heads(&new), "{at}");
        let [old_row, new_row] = [(&repo, &file), (&new, &to)]
            .map(|(repo, file)| look(repo, file, PUPIL).unwrap().unwrap());
        assert_eq!(old_row, new_row, "{at}");
        assert_eq!(new.lineage(), repo.lineage(), "{at}");
        assert_ne!(new.copy(), repo.copy(), "{at}");
        let texts = ["two", "one"].map(|text| text.as_bytes().to_vec());
        let mut notes = new.notes(WHY).unwrap();
        notes.sort_by(|a, b| b.cmp(a));
        assert_eq!(notes, texts, "{at}");
        assert_eq!(loads(&to, &self.pins), all(&self.pins), "{at}");
        assert!(recovered.left_out > 0, "{at}");
        assert_eq!(Repository::check_file(&to).unwrap(), [""; 0], "{at}");
        self.check_mark(&new, &recovered, &Connection::open(&file).unwrap());
        let (said, out) = self.act(&mut new, Act::Join);
        out.unwrap();
        drop(new);
        let pins = [&self.pins[..], &said].concat();
        assert_eq!(loads(&to, &pins), all(&pins), "{at}");
        assert!(is_exact(&to), "{at}");
        recovered
    }
    /// What the session of a file has worked out when it is opened, and once it is settled.
    fn values(&self, file: &Path) -> [Vec<Option<u64>>; 2] {
        let mut repo = quick(file).unwrap();
        let sessions = Arc::new(Sessions::of(&mut repo, saved::Bytes, saved::ROOMY).unwrap());
        let store = repo.load(Verify::Now).unwrap();
        let opened = sessions.open(&repo, PUPIL, saved::Sums, &store, saved::LIMITS);
        let mut session = opened.unwrap().unwrap();
        let all = |session: &Session<saved::Sums>| {
            let ticks = 0..session.ticks();
            let all = ticks.flat_map(|tick| (1..=saved::NODES).map(move |node| (tick, node)));
            all.map(|(tick, node)| session.value(tick, node).copied())
                .collect()
        };
        let opened = all(&session);
        let tip = Graph::open(&store, session.revision()).unwrap();
        session.settle(&tip).unwrap();
        [opened, all(&session)]
    }
    /// It says that it was recovered, and so does its backup.
    fn check_mark(&self, new: &Repository, recovered: &Recovered, from: &Connection) {
        let dir = Scratch::new("order-marked");
        let next = new.backup(&backup_in(&dir.0)).unwrap();
        let said = [new, &next].map(|repo| {
            let store = repo.load(Verify::Now).unwrap();
            repo.check_heads(&store, LIMIT).unwrap()
        });
        assert_eq!(said[0], said[1]);
        let lines: Vec<&str> = said[0].last().unwrap().lines().collect();
        let names: Vec<&str> = lines.iter().map(|l| l.split(' ').next().unwrap()).collect();
        let expected = [
            "knotrail.recovered",
            "lineage",
            "copy",
            "digest",
            "listing",
            "segments",
            "parts",
            "notes",
            "sessions",
            "entries",
            "ticks",
            "checkpoints",
            "indexes",
            "left_out",
            "unfit_checkpoints",
            "seconds",
        ];
        assert_eq!(names, expected);
        let of_all = from.query_row("SELECT digest FROM knotrail_meta", [], |r| r.get(0));
        let hex = |pin: Pin| pin.iter().map(|b| format!("{b:02x}")).collect::<String>();
        assert_eq!(lines[3], format!("digest {}", hex(of_all.unwrap())));
        assert_eq!(lines[4], format!("listing {}", hex(seal::listing(from))));
        assert_eq!(lines[5], format!("segments {}", recovered.segments));
        assert_eq!(lines[6], format!("parts {}", recovered.parts));
        assert_eq!(lines[7], format!("notes {}", recovered.notes));
        assert_eq!(lines[12], format!("indexes {}", recovered.indexes));
        assert_eq!(lines[13], format!("left_out {}", recovered.left_out));
        assert_eq!(lines[14], "unfit_checkpoints 0");
    }
}
/// Rows that lie in another place.
fn moved(order: &[usize]) -> usize {
    order.iter().enumerate().filter(|(i, at)| i != *at).count()
}
fn all_names(dir: &Path) -> BTreeSet<String> {
    let names = fs::read_dir(dir).unwrap();
    names
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect()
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
/// Also if nothing loaded before because the parts are out of order.
#[test]
fn what_is_out_of_order_can_be_recovered() {
    const NOTES: &str = "knotrail_note";
    let table = Table::new("order-recovery", 0);
    let step = amount(5, 1) as usize;
    for order in all_orders().into_iter().skip(1).step_by(step) {
        for name in [SEGMENTS, PARTS] {
            let damage = |file: &Path| reorder(file, name, &order);
            let recovered = table.check_recovery(&format!("{name} {order:?}"), &damage);
            let expected = if name == SEGMENTS {
                [moved(&order), 0, 0]
            } else {
                [0, moved(&order), 0]
            };
            assert_eq!(
                [recovered.segments, recovered.parts, recovered.notes],
                expected
            );
        }
    }
    for order in orders(&[0, 1, 2]).into_iter().skip(1) {
        let damage = |file: &Path| reorder(file, NOTES, &order);
        let recovered = table.check_recovery(&format!("{NOTES} {order:?}"), &damage);
        assert_eq!(
            [recovered.segments, recovered.parts, recovered.notes],
            [0, 0, moved(&order)]
        );
    }
}
/// Nothing of the new one is left, and the old one is as it was.
fn no_recovery(file: &Path, at: &str) -> Failure {
    let was = (fs::read(file).unwrap(), all_names(file.parent().unwrap()));
    let dir = Scratch::new("order-refused");
    let out = Repository::recover(file, &dir.file()).map(drop);
    assert!(nothing_left(&dir.file()), "{at}");
    let is = (fs::read(file).unwrap(), all_names(file.parent().unwrap()));
    assert!(was == is, "{at}");
    out.expect_err(at)
}
/// Whatever cannot be put in order by moving rows, or does not hold afterwards.
#[test]
fn nothing_uncertain_is_recovered() {
    const NOTES: &str = "knotrail_note";
    let table = Table::new("order-uncertain", 0);
    let run = |file: &Path, sql: &str| {
        let db = Connection::open(file).unwrap();
        assert_eq!(db.execute(sql, []).unwrap(), 1, "{sql}");
    };
    // Nothing is out of order.
    let copy = table.desk.scratch.copy("order-uncertain-act");
    let Failure::Io(e) = no_recovery(&copy.file(), "in order") else {
        panic!("another refusal");
    };
    assert_eq!(e.kind(), std::io::ErrorKind::InvalidInput);
    let order = [0, 1, 4, 3, 2];
    type Damages<'a> = [(&'a str, &'a dyn Fn(&Path), Damage); 9];
    let damages: Damages = [
        (
            "a segment instead of another",
            &|file| {
                run(
                    file,
                    "UPDATE knotrail_segment SET (level,pin,length,objects,part)=
                (SELECT level,pin,length,objects,part FROM knotrail_segment WHERE sequence=2)
                WHERE sequence=3",
                );
                reorder(file, SEGMENTS, &order);
            },
            Damage::Segments,
        ),
        (
            "a lost segment",
            &|file| {
                run(file, "DELETE FROM knotrail_segment WHERE sequence=3");
                reorder(file, SEGMENTS, &[0, 2, 1, 3]);
            },
            Damage::Segments,
        ),
        (
            "a lost part",
            &|file| {
                run(file, "DELETE FROM knotrail_part WHERE part=3");
                reorder(file, SEGMENTS, &order);
            },
            Damage::Segments,
        ),
        (
            "a part of nobody",
            &|file| {
                run(file, "INSERT INTO knotrail_part VALUES(99,x'00')");
                reorder(file, SEGMENTS, &order);
            },
            Damage::Segments,
        ),
        (
            "two segments with one number",
            &|file| {
                renumber(file, SEGMENTS, ROWS - 2, ROWS as u8);
            },
            Damage::Segments,
        ),
        (
            "a note instead of another",
            &|file| {
                copy_row(file, NOTES, 0, 1);
                reorder(file, NOTES, &[1, 0, 2]);
            },
            Damage::Notes,
        ),
        (
            "the content of another note",
            &|file| {
                run(
                    file,
                    "UPDATE knotrail_note SET data=
                (SELECT data FROM knotrail_note WHERE sequence=1) WHERE sequence=2",
                );
                reorder(file, NOTES, &[1, 0, 2]);
            },
            Damage::Notes,
        ),
        (
            "a wrong number of commits",
            &|file| {
                seal::change(file, "UPDATE knotrail_head SET commits=commits+1");
                reorder(file, SEGMENTS, &order);
            },
            Damage::Branches,
        ),
        (
            "a name of a branch",
            &|file| {
                run(
                    file,
                    "UPDATE knotrail_head SET branch='maim' WHERE branch='main'",
                );
                reorder(file, SEGMENTS, &order);
            },
            Damage::Branches,
        ),
    ];
    for (at, damage, part) in damages {
        let copy = table.desk.scratch.copy("order-uncertain-act");
        damage(&copy.file());
        assert_eq!(
            damaged::<()>(Err(no_recovery(&copy.file(), at))),
            part,
            "{at}"
        );
    }
}
/// Damage in what was saved of a session is not carried into a repository that is said to be
/// whole. No branch reaches the commit in the last case.
#[test]
fn no_recovery_hides_damage_of_a_session() {
    const NOTES: &str = "knotrail_note";
    let mut desk = Desk::new("order-session");
    let store = &mut desk.sample.store;
    let late = commit(store, &[desk.runs], &[put(1 << 40, 1)]).unwrap();
    let mut repo = quick(&desk.scratch.file()).unwrap();
    repo.publish("runs", &late, &[]).unwrap();
    let late = late.admit(store).unwrap();
    let mut session = saved::observed(&Graph::open(store, late).unwrap(), [3, 4]);
    desk.save(&mut repo, "late", &mut session);
    drop(repo);
    let turn = |file: &Path, table: &str| {
        let db = Connection::open(file).unwrap();
        let count = format!("SELECT count(*) FROM {table}");
        let count: i64 = db.query_row(&count, [], |r| r.get(0)).unwrap();
        drop(db);
        assert!(count > 1, "{table}");
        let order: Vec<usize> = (0..count as usize).rev().collect();
        reorder(file, table, &order);
    };
    let runs: String = desk.runs.iter().map(|b| format!("{b:02x}")).collect();
    let lose = |file: &Path| {
        let sql = format!(
            "UPDATE knotrail_head SET tip=x'{runs}',commits=commits-1 WHERE branch='runs';
             DELETE FROM knotrail_part;
             DELETE FROM knotrail_segment"
        );
        seal::change(file, &sql);
    };
    type Damaging<'a> = (&'a str, &'a dyn Fn(&Path));
    let sessions: [Damaging; 3] = [
        // In order, and with contents that do not belong there.
        ("tick", &|file| {
            let sql = "UPDATE knotrail_tick AS t SET (content,digest)=
                (SELECT content,digest FROM knotrail_tick WHERE session=t.session AND tick=1-t.tick)";
            Connection::open(file).unwrap().execute(sql, []).unwrap();
        }),
        ("tick lost", &|file| {
            let sql = "DELETE FROM knotrail_tick WHERE tick=1";
            Connection::open(file).unwrap().execute(sql, []).unwrap();
        }),
        ("commit", &lose),
    ];
    let hidden = sessions.iter().filter(|(at, damage)| {
        let copy = desk.scratch.copy("order-session-act");
        damage(&copy.file());
        turn(&copy.file(), NOTES);
        let dir = Scratch::new("order-session-new");
        let out = Repository::recover(&copy.file(), &dir.file()).map(drop);
        println!("{at}: {out:?}");
        out.is_ok() || !nothing_left(&dir.file())
    });
    let hidden: Vec<&str> = hidden.map(|(at, _)| *at).collect();
    assert!(hidden.is_empty(), "{hidden:?}");
}
/// Rows of segments were lost and their parts are still there. They are the only trace, so
/// nothing removes them, and whatever loads still does.
#[test]
fn parts_of_nobody_are_kept_and_never_written_on() {
    let table = Table::new("order-nobody", 0);
    // The last one is what a new part would follow on.
    for (lost, goes_on) in [(2, true), (ROWS, false)] {
        let copy = table.desk.scratch.copy("order-nobody-act");
        let file = copy.file();
        let db = Connection::open(&file).unwrap();
        let sql = "DELETE FROM knotrail_segment WHERE sequence=?1";
        assert_eq!(db.execute(sql, [lost as i64]).unwrap(), 1);
        drop(db);
        let before = loads(&file, &table.pins);
        assert!(!before.is_empty());
        let mut repo = quick(&file).unwrap();
        let out = repo.compact(&table.store, &table.pins, LIMIT);
        assert_eq!(damaged(out), Damage::Segments);
        assert_eq!(damaged(repo.backup(&backup_in(&copy.0))), Damage::Segments);
        let store = repo.load(Verify::Now).unwrap();
        assert_eq!(damaged(repo.check_heads(&store, LIMIT)), Damage::Segments);
        drop(repo);
        let was = rows(&file, PARTS);
        let out = quick(&file)
            .unwrap()
            .publish(MAIN, &table.desk.sample.next, &[]);
        match goes_on {
            true => drop(out.unwrap()),
            false => assert_eq!(damaged(out), Damage::Segments),
        }
        assert!(rows(&file, PARTS).starts_with(&was));
        assert!(loads(&file, &table.pins).is_superset(&before));
    }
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
        table.check_recovery(&format!("{pair:?}"), &damage);
    }
    assert!(refused > 0);
}
/// Of the table of notes.
const NOTE_INDEX: &str = "sqlite_autoindex_knotrail_note_1";
/// Nothing else is wrong, and no row has to move.
#[test]
fn a_damaged_index_alone_is_made_again() {
    let table = Table::new("order-index", 0);
    let (copy, dir) = (
        table.desk.scratch.copy("order-index-act"),
        Scratch::new("order-index-new"),
    );
    exchange(&copy.file(), NOTE_INDEX, (0, 1));
    assert_ne!(Repository::check_file(&copy.file()).unwrap(), [""; 0]);
    let (_, done) = Repository::recover(&copy.file(), &dir.file()).unwrap();
    assert_eq!(
        (done.indexes, done.segments, done.parts, done.notes),
        (1, 0, 0, 0)
    );
    assert_eq!(Repository::check_file(&dir.file()).unwrap(), [""; 0]);
}
/// Orders of five rows of each table of sessions, all of them in a long run. Every row is
/// there again. After every tenth, the repository is compacted, and every session opens, computes the same and goes
/// on.
#[test]
fn sessions_out_of_order_can_be_recovered() {
    const TABLES: [(&str, &str); 4] = [
        (
            "knotrail_session",
            "id||name||format||hex(digest)||hex(content)",
        ),
        (
            "knotrail_log",
            "session||':'||number||hex(digest)||hex(entry)",
        ),
        (
            "knotrail_tick",
            "session||':'||tick||hex(digest)||hex(content)",
        ),
        (
            "knotrail_checkpoint",
            "rowid||':'||session||':'||number||hex(content)",
        ),
    ];
    let desk = Desk::new("order-sessions");
    let mut repo = desk.open();
    let sessions = Arc::new(Sessions::of(&mut repo, saved::Bytes, saved::ROOMY).unwrap());
    let store = repo.load(Verify::Now).unwrap();
    let tip = Graph::open(&store, desk.runs).unwrap();
    let names = [PUPIL, "b", "c", "d", "e"];
    for (name, value) in names[1..].iter().zip(3..) {
        let mut session = desk.session([value]);
        sessions.save(&mut repo, name, &mut session).unwrap();
        if value < 5 {
            continue;
        }
        let checkpoint = session.checkpoint(&tip, &saved::Bytes).unwrap();
        sessions
            .save_checkpoint(&mut repo, name, &mut session, &checkpoint)
            .unwrap();
    }
    drop((sessions, repo));
    let read = |file: &Path| {
        TABLES.map(|(table, columns)| {
            let sql = format!("SELECT {columns} AS row FROM {table} NOT INDEXED ORDER BY row");
            let db = Connection::open(file).unwrap();
            let mut stmt = db.prepare(&sql).unwrap();
            let rows = stmt.query_map([], |r| r.get::<_, String>(0)).unwrap();
            rows.map(Result::unwrap).collect::<Vec<_>>()
        })
    };
    let open = |file: &Path| {
        let mut repo = quick(file).unwrap();
        let sessions = Arc::new(Sessions::of(&mut repo, saved::Bytes, saved::ROOMY).unwrap());
        names.map(|name| {
            let opened = sessions.open(&repo, name, saved::Sums, &store, saved::LIMITS);
            let mut session = opened.unwrap().unwrap();
            session.settle(&tip).unwrap();
            let causes = saved::live(&session);
            session.observe(&tip, [(1, 9)]).unwrap();
            sessions.save(&mut repo, name, &mut session).unwrap();
            causes
        })
    };
    let (right, rows) = (
        open(&desk.scratch.copy("order-sessions-whole").file()),
        read(&desk.scratch.file()),
    );
    for (i, (table, _)) in TABLES.into_iter().enumerate() {
        let count = rows_on(&desk.scratch.file(), table);
        assert!(count >= 2, "{table}");
        let step = amount(4, 1) as usize;
        for (number, order) in all_orders().into_iter().step_by(step).enumerate() {
            // The rows behind these stay where they are.
            let first: Vec<usize> = order.into_iter().filter(|row| *row < count).collect();
            let order = [first.clone(), (first.len()..count).collect()].concat();
            if order.is_sorted() {
                continue;
            }
            let at = format!("{table} {order:?}");
            let copy = desk.scratch.copy("order-sessions-act");
            reorder(&copy.file(), table, &order);
            let was = fs::read(copy.file()).unwrap();
            let dir = Scratch::new("order-sessions-new");
            let (mut new, done) = Repository::recover(&copy.file(), &dir.file()).unwrap();
            assert!(was == fs::read(copy.file()).unwrap(), "{at}");
            let mut expected = [0; 4];
            expected[i] = moved(&order);
            let moved = [done.sessions, done.entries, done.ticks, done.checkpoints];
            assert_eq!(moved, expected, "{at}");
            assert!(done.unfit_checkpoints.is_empty(), "{at}");
            assert_eq!(read(&dir.file()), rows, "{at}");
            assert_eq!(
                Repository::check_file(&dir.file()).unwrap(),
                [""; 0],
                "{at}"
            );
            if number % 10 != 1 {
                continue;
            }
            new.compact(&store, &[], LIMIT).unwrap();
            assert!(have_all(&new, &[desk.runs]), "{at}");
            drop(new);
            assert_eq!(open(&dir.file()), right, "{at}");
        }
    }
}
fn have_all(repo: &Repository, commits: &[Pin]) -> bool {
    let store = repo.load(Verify::Now).unwrap();
    let mut commits = commits.iter();
    commits.all(|commit| verify_history(&store, *commit, LIMIT).is_ok())
}
/// Those that are what the log says are there again byte for byte. The others are named, and
/// what is there of them is kept.
#[test]
fn checkpoints_are_kept_and_those_that_do_not_fit_are_named() {
    const ROWS: &str = "SELECT session||':'||number||' '||hex(content) FROM knotrail_checkpoint";
    let table = Table::new("order-checkpoints", 0);
    let mut repo = table.desk.open();
    let sessions = Arc::new(Sessions::of(&mut repo, saved::Bytes, saved::ROOMY).unwrap());
    let opened = sessions.open(&repo, PUPIL, saved::Sums, &table.store, saved::LIMITS);
    let mut session = opened.unwrap().unwrap();
    let tip = Graph::open(&table.store, session.revision()).unwrap();
    for value in [3, 4] {
        session.observe(&tip, [(1, value)]).unwrap();
        sessions.save(&mut repo, PUPIL, &mut session).unwrap();
        let checkpoint = session.checkpoint(&tip, &saved::Bytes).unwrap();
        sessions
            .save_checkpoint(&mut repo, PUPIL, &mut session, &checkpoint)
            .unwrap();
    }
    drop((sessions, repo));
    let read = |file: &Path, sql: &str| -> Vec<String> {
        let db = Connection::open(file).unwrap();
        let mut stmt = db.prepare(sql).unwrap();
        let rows = stmt.query_map([], |r| r.get(0)).unwrap();
        rows.map(Result::unwrap).collect()
    };
    let numbers = "SELECT session||':'||number FROM knotrail_checkpoint ORDER BY number";
    let numbers = read(&table.desk.scratch.file(), numbers);
    let [first, last] = &numbers[..] else {
        panic!("{numbers:?}");
    };
    let session = first.split(':').next().unwrap();
    let nobody = format!("{session}:99");
    let of_first = "number=(SELECT min(number) FROM knotrail_checkpoint)";
    for (sql, unfit) in [
        ("", vec![]),
        (
            "UPDATE knotrail_checkpoint SET content=zeroblob(9) WHERE {}",
            vec![first],
        ),
        ("DELETE FROM knotrail_checkpoint WHERE {}", vec![first]),
        ("DELETE FROM knotrail_checkpoint", vec![first, last]),
        (
            "UPDATE knotrail_checkpoint SET content=
             (SELECT content FROM knotrail_checkpoint ORDER BY number DESC LIMIT 1)",
            vec![first],
        ),
        (
            "INSERT INTO knotrail_checkpoint SELECT session,99,content
             FROM knotrail_checkpoint WHERE {}",
            vec![&nobody],
        ),
    ] {
        let copy = table.disordered(SEGMENTS, &[0, 1, 4, 3, 2]);
        let sql = sql.replace("{}", of_first);
        Connection::open(copy.file())
            .unwrap()
            .execute_batch(&sql)
            .unwrap();
        let dir = Scratch::new("order-checkpoints-new");
        let (repo, done) = Repository::recover(&copy.file(), &dir.file()).unwrap();
        assert_eq!(read(&dir.file(), ROWS), read(&copy.file(), ROWS), "{sql}");
        let named = done.unfit_checkpoints.iter();
        let named: Vec<String> = named
            .map(|one| format!("{session}:{}", one.entry))
            .collect();
        assert!(done
            .unfit_checkpoints
            .iter()
            .all(|one| one.session == PUPIL));
        assert_eq!(named.iter().collect::<Vec<_>>(), unfit, "{sql}");
        let said = repo.check_heads(&table.store, LIMIT).unwrap().remove(0);
        let line = said
            .lines()
            .find(|line| line.starts_with("unfit_checkpoints"));
        let places: String = named.iter().map(|place| format!(" {place}")).collect();
        let expected = format!("unfit_checkpoints {}{places}", named.len());
        assert_eq!(line, Some(expected.as_str()), "{sql}");
    }
    // Nothing else is wrong, and a backup would keep it. The session opens without it.
    let copy = table.desk.scratch.copy("order-checkpoints-alone");
    let sql = "UPDATE knotrail_checkpoint SET content=zeroblob(9)";
    let db = Connection::open(copy.file()).unwrap();
    db.execute_batch(sql).unwrap();
    drop(db);
    let dir = Scratch::new("order-checkpoints-new");
    let refused = Repository::recover(&copy.file(), &dir.file()).map(drop);
    let Err(Failure::Io(e)) = refused else {
        panic!("{refused:?}");
    };
    assert_eq!(e.kind(), std::io::ErrorKind::InvalidInput);
    let entry = first.split(':').nth(1).unwrap();
    let named = format!("entry {entry} of the saved session {PUPIL:?}");
    assert!(e.to_string().contains(&named), "{e}");
    assert!(!e.to_string().contains("make a backup"), "{e}");
    assert!(nothing_left(&dir.file()));
    let mut repo = Repository::open(&copy.file(), Durability::System).unwrap();
    let sessions = Arc::new(Sessions::of(&mut repo, saved::Bytes, saved::ROOMY).unwrap());
    let opened = sessions.open(&repo, PUPIL, saved::Sums, &table.store, saved::LIMITS);
    let mut session = opened.unwrap().unwrap();
    session.observe(&tip, [(1, 5)]).unwrap();
    sessions.save(&mut repo, PUPIL, &mut session).unwrap();
    // A session was lost with it.
    let copy = table.disordered(SEGMENTS, &[0, 1, 4, 3, 2]);
    let sql = "INSERT INTO knotrail_checkpoint SELECT 77,number,content FROM knotrail_checkpoint";
    Connection::open(copy.file())
        .unwrap()
        .execute_batch(sql)
        .unwrap();
    let dir = Scratch::new("order-checkpoints-new");
    let refused = Repository::recover(&copy.file(), &dir.file()).map(drop);
    assert_eq!(damaged(refused), Damage::Sessions);
    assert!(nothing_left(&dir.file()));
}
/// Until then the audit of the session refuses as after `forget_results`.
#[test]
fn results_left_out_are_there_after_the_next_save() {
    let table = Table::new("order-results", 0);
    let (copy, dir) = (
        table.disordered(SEGMENTS, &[0, 1, 4, 3, 2]),
        Scratch::new("order-results-new"),
    );
    let (mut repo, _) = Repository::recover(&copy.file(), &dir.file()).unwrap();
    let lineage = repo.lineage();
    let audit = || {
        let mut db = Connection::open(dir.file()).unwrap();
        let tx = db.transaction().unwrap();
        tables::audit(&tx, &lineage, PUPIL)
    };
    assert!(matches!(audit(), Err(Failed::Derived)));
    let store = repo.load(Verify::Now).unwrap();
    let sessions = Arc::new(Sessions::of(&mut repo, saved::Bytes, saved::ROOMY).unwrap());
    let opened = sessions.open(&repo, PUPIL, saved::Sums, &store, saved::LIMITS);
    let mut session = opened.unwrap().unwrap();
    let tip = Graph::open(&store, session.revision()).unwrap();
    session.observe(&tip, [(1, 3)]).unwrap();
    sessions.save(&mut repo, PUPIL, &mut session).unwrap();
    assert!(audit().unwrap().lost.is_empty());
}
/// Two rows of one page of any table or index are exchanged, or one is there twice, while
/// segments are out of order too. The new repository is right in everything, or there is
/// none.
#[test]
fn damage_elsewhere_is_repaired_or_refused() {
    let table = Table::new("order-elsewhere", 0);
    let whole = table.values(&table.desk.scratch.copy("order-elsewhere-whole").file());
    assert!(whole[0] == whole[1] && whole[0].iter().all(Option::is_some));
    let left_out = [vec![None; whole[0].len()], whole[1].clone()];
    let names: Vec<String> = {
        let named = "SELECT name FROM sqlite_schema WHERE rootpage>0 AND name LIKE '%knotrail%'";
        let db = table.desk.db();
        let mut stmt = db.prepare(named).unwrap();
        let names = stmt.query_map([], |r| r.get(0)).unwrap();
        names.map(Result::unwrap).collect()
    };
    type Harm<'a> = (&'a str, &'a dyn Fn(&Path, &str));
    let harms: [Harm; 3] = [
        ("exchanged", &|file, name| exchange(file, name, (0, 1))),
        ("first twice", &|file, name| double(file, name, (0, 1))),
        ("second twice", &|file, name| double(file, name, (1, 0))),
    ];
    let (mut recovered, mut refused) = (vec![], vec![]);
    for name in names.iter().filter(|name| *name != SEGMENTS) {
        if rows_on(&table.desk.scratch.file(), name) < 2 {
            println!("{name} has too few rows");
            continue;
        }
        for (how, harm) in harms {
            let at = format!("{name}, {how}");
            let copy = table.disordered(SEGMENTS, &[0, 1, 4, 3, 2]);
            let (file, dir) = (copy.file(), Scratch::new("order-elsewhere-new"));
            harm(&file, name);
            let was = fs::read(&file).unwrap();
            match Repository::recover(&file, &dir.file()) {
                Err(e) => {
                    println!("{at}: {e:?}");
                    assert!(nothing_left(&dir.file()), "{at}");
                    refused.push(at.clone());
                }
                Ok((new, done)) => {
                    let made = usize::from(name == NOTE_INDEX);
                    assert_eq!((done.indexes, done.segments), (made, 2), "{at}");
                    drop(new);
                    let new = dir.file();
                    assert_eq!(Repository::check_file(&new).unwrap(), [""; 0], "{at}");
                    assert_eq!(loads(&new, &table.pins), all(&table.pins), "{at}");
                    assert_eq!(table.values(&new), left_out, "{at}");
                    recovered.push(at.clone());
                }
            }
            assert!(was == fs::read(&file).unwrap(), "{at}");
        }
    }
    let named = |name: &str, how: &str| format!("{name}, {how}");
    for (how, _) in harms {
        // An index follows from its table, and results from the logs.
        for name in [
            NOTE_INDEX,
            "sqlite_autoindex_knotrail_result_1",
            "knotrail_placed",
            "knotrail_placed_until",
            "knotrail_result",
            "knotrail_derived",
        ] {
            assert!(recovered.contains(&named(name, how)), "{name}, {how}");
        }
        for name in ["knotrail_sum", "knotrail_head"] {
            assert!(refused.contains(&named(name, how)), "{name}, {how}");
        }
        for name in [PARTS, "knotrail_note", "knotrail_log", "knotrail_tick"] {
            let out = if how == "exchanged" {
                &recovered
            } else {
                &refused
            };
            assert!(out.contains(&named(name, how)), "{name}, {how}");
        }
    }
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
        let failure = no_recovery(&copy.file(), &format!("{pair:?}"));
        assert_eq!(damaged::<()>(Err(failure)), Damage::Segments, "{pair:?}");
        assert!(was == fs::read(copy.file()).unwrap(), "{pair:?}");
    }
}
/// The index still has the right name, so the digest fits until it is made again from the
/// table. A backup takes the index as it is, opens like the original and has the same damage.
#[test]
fn a_changed_name_of_a_feature_leaves_no_new_repository() {
    const NAME: &str = "sessions";
    let table = Table::new("order-feature", 0);
    for byte in 0..NAME.len() {
        let copy = table.desk.scratch.copy("order-feature-act");
        let file = copy.file();
        change_text(&file, "knotrail_feature", NAME, byte);
        let found = Repository::check_file(&file).unwrap();
        assert!(!found.is_empty(), "{byte}");
        let failure = no_recovery(&file, &format!("byte {byte}"));
        assert_eq!(damaged::<()>(Err(failure)), Damage::Repository, "{byte}");
        let to = backup_in(&copy.0);
        drop(quick(&file).unwrap().backup(&to).unwrap());
        assert_eq!(Repository::check_file(&to).unwrap(), found, "{byte}");
    }
}
/// The parts that are there are in order and begin with the first, and the rest is not
/// there. A copy would look whole to whoever does not ask for the last one.
#[test]
fn no_backup_is_made_without_the_last_parts() {
    let table = Table::new("order-end", 6);
    let copy = table.desk.scratch.copy("order-end-act");
    let file = copy.file();
    let before = rows(&file, PARTS);
    first_child_for_all(&file, PARTS);
    let left = rows(&file, PARTS);
    assert!(!left.is_empty() && left.len() < before.len() && before.starts_with(&left));
    let was = fs::read(&file).unwrap();
    let to = backup_in(&copy.0);
    let out = quick(&file).unwrap().backup(&to);
    assert_eq!(damaged(out), Damage::Segments);
    assert!(nothing_left(&to));
    let failure = no_recovery(&file, "the last parts");
    assert_eq!(damaged::<()>(Err(failure)), Damage::Segments);
    assert!(was == fs::read(&file).unwrap());
}
/// Every other page can still be found there, and a commit that needs no other loads when
/// it is read piece by piece. Publishing goes on until sixteen segments are due to be
/// joined. A join would remove a part at both places of the page, so it is refused.
#[test]
fn no_join_removes_a_page_that_is_there_twice() {
    let table = Table::new("order-join", 6);
    let pages = children(&table.desk.scratch.file(), PARTS);
    let before_join = 15 - ROWS;
    let (mut loaded, mut most) = (0, 0);
    let pairs = (1..pages).step_by(amount(2, 1) as usize);
    for pair in pairs.flat_map(|i| [(i - 1, i), (i, i - 1)]) {
        let copy = table.desk.scratch.copy("order-join-act");
        let file = copy.file();
        double_child(&file, PARTS, pair);
        let before = loads(&file, &table.pins);
        let was = fs::read(&file).unwrap();
        let out = quick(&file)
            .unwrap()
            .compact(&table.store, &table.pins, LIMIT);
        refused_whole(out, &format!("{pair:?}"));
        assert!(was == fs::read(&file).unwrap(), "{pair:?}");
        let mut said = 0;
        for next in &table.more {
            let was = (fs::read(&file).unwrap(), names(&copy.0));
            let out = quick(&file).unwrap().publish(SMALL, next, &[]);
            if out.is_ok() {
                said += 1;
                continue;
            }
            assert_eq!(damaged(out), Damage::Segments, "{pair:?}");
            assert!(
                was == (fs::read(&file).unwrap(), names(&copy.0)),
                "{pair:?}"
            );
            break;
        }
        let after = loads(&file, &table.pins);
        assert!(after.is_superset(&before), "{pair:?}: a commit is lost");
        assert!(said <= before_join, "{pair:?}: {said}");
        loaded += before.len();
        most = most.max(said);
    }
    assert!(loaded > 0);
    assert_eq!(most, before_join);
}
/// The sixteen are whole, and one page of theirs is named for an older segment too. The
/// join would have read all that it needs and removed the page for both.
#[test]
fn a_join_leaves_an_older_segment_that_shares_a_page() {
    let table = Table::new("order-shared", 6);
    let last = MORE - 1;
    let mut repo = table.desk.open();
    for next in &table.more[..last] {
        repo.publish(SMALL, next, &[]).unwrap();
    }
    drop(repo);
    let pins: Vec<Pin> = table.more[..last].iter().map(Commit::pin).collect();
    let pins = [&table.pins[..], &pins].concat();
    let origin = table.desk.scratch.file();
    assert_eq!(rows(&origin, SEGMENTS).len(), 16);
    let pages = children(&origin, PARTS);
    let mut loaded = 0;
    // The last pages are those of the newest segments.
    let pairs = (pages - 3..pages).flat_map(|i| (0..pages - 3).map(move |j| (i, j)));
    for pair in pairs.step_by(amount(3, 1) as usize) {
        let copy = table.desk.scratch.copy("order-shared-act");
        let file = copy.file();
        double_child(&file, PARTS, pair);
        let before = loads(&file, &pins);
        let was = (fs::read(&file).unwrap(), names(&copy.0));
        let out = quick(&file).unwrap().publish(SMALL, &table.more[last], &[]);
        let after = loads(&file, &pins);
        assert!(after.is_superset(&before), "{pair:?}: a commit is lost");
        assert_eq!(damaged(out), Damage::Segments, "{pair:?}");
        assert!(
            was == (fs::read(&file).unwrap(), names(&copy.0)),
            "{pair:?}"
        );
        loaded += before.len();
    }
    assert!(loaded > 0);
}
/// The last page of the parts is taken for one that has notes. A new part would be written
/// among them, and then the notes would be refused.
#[test]
fn no_part_is_written_among_the_notes() {
    const NOTES: &str = "knotrail_note";
    let table = Table::new("order-foreign", 6);
    let mut tried = 0;
    for count in (20..160).step_by(amount(35, 7) as usize) {
        let copy = table.desk.scratch.copy("order-foreign-act");
        let file = copy.file();
        let notes: Vec<Note> = (0..count)
            .map(|n| note(WHY, &format!("{n:0>90}")))
            .collect();
        quick(&file).unwrap().add_notes(&notes).unwrap();
        if children(&file, PARTS) == 0 || rows(&file, NOTES).len() < 40 {
            continue;
        }
        tried += 1;
        last_child_of_another(&file, PARTS, NOTES);
        let was = (fs::read(&file).unwrap(), names(&copy.0));
        let mut repo = quick(&file).unwrap();
        let held = repo.notes(WHY).unwrap();
        let out = repo.publish(MAIN, &table.desk.sample.next, &[]);
        assert_eq!(damaged(out), Damage::Segments, "{count}");
        assert_eq!(repo.notes(WHY).unwrap(), held, "{count}");
        drop(repo);
        assert!(was == (fs::read(&file).unwrap(), names(&copy.0)), "{count}");
    }
    assert!(tried > 0);
}
/// The parts are exactly those of the segments, and the last of them is the last one.
fn is_exact(file: &Path) -> bool {
    let db = Connection::open(file).unwrap();
    let mut stmt = db
        .prepare("SELECT part,part+(length+4031)/4032 FROM knotrail_segment ORDER BY part")
        .unwrap();
    let ranges = stmt.query_map([], |r| Ok(r.get(0)?..r.get(1)?)).unwrap();
    let expected: Vec<i64> = ranges.flat_map(Result::unwrap).collect();
    rows(file, PARTS) == expected
}
/// Whatever is refused above holds in every repository that nothing has damaged: after
/// joins, packs, compactions, writes that failed, copies, and with two writers.
#[test]
fn a_healthy_repository_is_never_refused() {
    for seed in 1..=amount(6, 200) {
        let mut random = Random(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15));
        let mut below = |n: u64| (random.draw() >> 20) % n;
        let scratch = Scratch::new("order-healthy");
        let mut file = scratch.file();
        let mut repo = Repository::create(&file, Durability::System).unwrap();
        let mut other = quick(&file).unwrap();
        let mut store = Store::new();
        let mut tips: [Option<Pin>; 2] = [None; 2];
        let largest = [40, 4000, 60_000][below(3) as usize];
        for step in 0..150 {
            let at = format!("seed {seed}, step {step}");
            let act = below(100);
            let b = below(2) as usize;
            let name = [MAIN, SIDE][b];
            if act < 88 {
                // A few of the contents come back, so that segments share objects.
                let long = vec![below(5) as u8; below(largest) as usize];
                let nodes: u64 = if act < 3 { 30 } else { 1 };
                let edit = |id| {
                    let long = [("long", Value::Bytes(&long))];
                    Edit::PutNode(1 + id, Body::new("Op", 1, &long).unwrap())
                };
                let edits: Vec<Edit> = (0..nodes).map(edit).collect();
                let parents: Vec<Pin> = tips[b].into_iter().collect();
                let next = commit(&store, &parents, &edits).unwrap();
                let writer = if below(2) == 0 { &mut repo } else { &mut other };
                let notes = [note(WHY, &at)];
                if act < 80 {
                    match act % 12 {
                        0 => writer.publish_packed(name, &next, &notes),
                        _ => writer.publish(name, &next, &notes),
                    }
                    .unwrap_or_else(|e| panic!("{at}: {e:?}"));
                    tips[b] = Some(next.admit(&mut store).unwrap());
                } else {
                    // Refused after its parts were written.
                    let stale = commit(&store, &[], &edits).unwrap();
                    let out = writer.publish(name, &stale, &notes);
                    assert!(out.is_err() || tips[b].is_none(), "{at}");
                    if out.is_ok() {
                        tips[b] = Some(stale.admit(&mut store).unwrap());
                    }
                }
            } else if act < 92 {
                repo.compact(&store, &[], LIMIT)
                    .unwrap_or_else(|e| panic!("{at}: {e:?}"));
            } else if act < 96 {
                let to = scratch.0.join(format!("copy{step}"));
                if act < 94 {
                    drop(repo.backup(&to).unwrap_or_else(|e| panic!("{at}: {e:?}")));
                } else {
                    let branches = repo.branches().unwrap();
                    Repository::restore(&to, &store, &branches, &[], LIMIT).unwrap();
                }
                file = to;
                repo = quick(&file).unwrap();
                other = quick(&file).unwrap();
            } else {
                repo = quick(&file).unwrap();
            }
            assert!(is_exact(&file), "{at}");
        }
        repo.check_heads(&repo.load(Verify::Now).unwrap(), LIMIT)
            .unwrap();
        complete(&file);
        assert_eq!(Repository::check_file(&file).unwrap(), [""; 0]);
    }
}
/// What was put in order is read back as a whole. If a byte is wrong as well, or a pack,
/// there is no new repository.
#[test]
fn a_recovered_repository_is_whole_or_not_there() {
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
        damage(&copy.file());
        reorder(&copy.file(), SEGMENTS, &[0, 1, 4, 3, 2]);
        match no_recovery(&copy.file(), at) {
            Failure::Damaged(part) => assert_eq!((at, part), ("part", Damage::Segments)),
            Failure::Io(e) => {
                let is = (at, e.kind());
                assert_eq!(is, ("pack", std::io::ErrorKind::InvalidData));
            }
            other => panic!("{other:?}"),
        }
    }
}
/// Every commit loads, and whoever checks is told all the same.
#[test]
fn a_check_names_segments_that_are_out_of_order() {
    let table = Table::new("order-check", 0);
    let mut refused = 0;
    for name in [SEGMENTS, PARTS] {
        for order in all_orders().into_iter().step_by(7) {
            let copy = table.disordered(name, &order);
            let repo = quick(&copy.file()).unwrap();
            let out = repo.check_heads(&table.store, LIMIT);
            match order.is_sorted() {
                true => drop(out.unwrap()),
                false => assert_eq!(damaged(out), Damage::Segments, "{name} {order:?}"),
            }
            // Whoever loads learns why it does not work.
            let out = repo.load(Verify::Now).map(drop);
            if out.is_err() {
                assert_eq!(damaged(out), Damage::Segments, "{name} {order:?}");
                refused += 1;
            }
        }
    }
    assert!(refused > 0);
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
