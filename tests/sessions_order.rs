#![cfg(all(feature = "compute", feature = "sqlite"))]
//! Rows that are out of order on their page. Each of them is whole, and so is their sum,
//! but SQLite does not find every one and says nothing. Whoever goes on then has every
//! answer of a session that never stopped.
#[path = "saved/desk.rs"]
mod desk;
#[allow(dead_code)]
mod saved;
#[path = "saved/scratch.rs"]
mod scratch;

use desk::{Desk, NAME, OTHER, ROOMY};
use knotrail::{
    compute::{
        tables::{self, Failed},
        Evaluation, Options, Session, Sessions,
    },
    ordered2::{commit, Body, Durability, Edit, Graph, Repository, Store},
    Pin,
};
use rusqlite::Connection;
use saved::{observed, Bytes, Sums, LIMITS, NODES};
use scratch::Scratch;
use std::{
    env, fs,
    path::{Path, PathBuf},
    sync::Arc,
};

const PAGE: usize = 4096;
/// Saved in this order, so the rows of the second lie between those of the others.
const NAMES: [&str; 3] = [NAME, OTHER, "third"];
const TICKS: u64 = 3;
/// How many exchanges are tried on each tree, spread over all of them.
const PAIRS: usize = 16;

/// What somebody does with a session that he opened.
#[derive(Clone, Copy, Debug)]
enum Act {
    /// Observe a tick and correct an earlier one.
    GoOn,
    /// Correct a tick and compute nothing, so that no new row takes the place of an old
    /// one.
    Doubt,
}
impl Act {
    fn options(self) -> Options {
        let evaluation = match self {
            Self::GoOn => Evaluation::Eager,
            Self::Doubt => Evaluation::OnDemand,
        };
        Options {
            evaluation,
            ..LIMITS
        }
    }
    fn run(self, s: &mut Session<Sums>, g: &Graph<'_>) {
        if let Self::GoOn = self {
            s.observe(g, [(1, 7)]).unwrap();
        }
        s.intervene(g, 1, 2, Some(50)).unwrap();
    }
}
/// Every value and its cause.
fn answers(s: &mut Session<Sums>, g: &Graph<'_>) -> Vec<(Option<u64>, Option<Pin>)> {
    s.settle(g).unwrap();
    let places = (0..s.ticks()).flat_map(|tick| (1..=NODES).map(move |id| (tick, id)));
    let answer = |(tick, id)| (s.value(tick, id).copied(), s.cause(tick, id));
    places.map(answer).collect()
}
fn begun(name: usize, g: &Graph<'_>) -> Session<Sums> {
    let first = 10 * name as u64;
    observed(g, (0..TICKS).map(|tick| first + tick))
}
#[derive(Clone, Copy, Debug)]
enum Damage {
    /// The places of two rows on their page.
    Exchange(usize, usize),
    /// One bit at the end of the row that this place names.
    Flip(usize),
}
/// Three sessions in one file, whose bytes can be changed.
struct Damaged {
    scratch: Scratch,
    store: Store<'static>,
    tip: Pin,
    whole: Vec<u8>,
}
impl Damaged {
    fn new() -> Self {
        let mut desk = Desk::new();
        let sessions = desk.sessions(ROOMY);
        for (number, name) in NAMES.iter().enumerate() {
            let mut s = begun(number, &desk.graph());
            sessions.save(&mut desk.repo, name, &mut s).unwrap();
        }
        drop(sessions);
        let Desk {
            scratch,
            repo,
            store,
            tip,
        } = desk;
        // Whoever closes the file last leaves no log beside it.
        drop(repo);
        assert!(!scratch.0.join("graph-wal").exists());
        Self {
            whole: fs::read(scratch.0.join("graph")).unwrap(),
            scratch,
            store,
            tip,
        }
    }
    fn file(&self) -> PathBuf {
        self.scratch.0.join("graph")
    }
    fn graph(&self) -> Graph<'_> {
        Graph::open(&self.store, self.tip).unwrap()
    }
    fn number<const N: usize>(&self, at: usize) -> usize {
        let bytes = self.whole[at..at + N].iter();
        bytes.fold(0, |number, byte| number << 8 | usize::from(*byte))
    }
    /// The two bytes that say where a row is, for every row of each page of a tree.
    fn pages(&self, tree: &str) -> Vec<Vec<usize>> {
        fs::write(self.file(), &self.whole).unwrap();
        let root = "SELECT rootpage FROM sqlite_schema WHERE name=?1";
        let db = Connection::open(self.file()).unwrap();
        let root: u32 = db.query_row(root, [tree], |r| r.get(0)).unwrap();
        let (mut pages, mut next) = (vec![], vec![root as usize]);
        while let Some(page) = next.pop() {
            let at = (page - 1) * PAGE;
            let is_leaf = matches!(self.whole[at], 0x0a | 0x0d);
            let first = at + if is_leaf { 8 } else { 12 };
            let rows = 0..self.number::<2>(at + 3);
            let rows: Vec<usize> = rows.map(|row| first + 2 * row).collect();
            if !is_leaf {
                next.push(self.number::<4>(at + 8));
                next.extend(
                    rows.iter()
                        .map(|row| self.number::<4>(at + self.number::<2>(*row))),
                );
            }
            pages.push(rows);
        }
        pages
    }
    /// Rows of the same page.
    fn pairs(&self, tree: &str) -> Vec<(usize, usize)> {
        let pairs = |rows: Vec<usize>| {
            let firsts = 0..rows.len();
            let pairs = firsts.flat_map(move |j| (0..j).map(move |i| (i, j)));
            pairs.map(move |(i, j)| (rows[i], rows[j]))
        };
        let pairs: Vec<_> = self.pages(tree).into_iter().flat_map(pairs).collect();
        assert!(!pairs.is_empty());
        // All of them take minutes.
        let step = match env::var_os("KNOTRAIL_LONG") {
            Some(_) => 1,
            None => pairs.len().div_ceil(PAIRS),
        };
        pairs.into_iter().step_by(step).collect()
    }
    /// Every way to damage a tree that is tried.
    fn damages(&self, tree: &str) -> Vec<Damage> {
        let exchanged = self.pairs(tree).into_iter();
        let mut all: Vec<_> = exchanged.map(|(i, j)| Damage::Exchange(i, j)).collect();
        if self.is_index(tree) {
            let cells: Vec<usize> = self.pages(tree).concat();
            let step = cells.len().div_ceil(PAIRS);
            all.extend(cells.into_iter().step_by(step).map(Damage::Flip));
        }
        all
    }
    fn is_index(&self, tree: &str) -> bool {
        let db = Connection::open(self.file()).unwrap();
        let kind = "SELECT type='index' FROM sqlite_schema WHERE name=?1";
        db.query_row(kind, [tree], |r| r.get(0)).unwrap()
    }
    /// Write the file with two rows exchanged.
    fn exchange(&self, i: usize, j: usize) {
        self.damage(Damage::Exchange(i, j));
    }
    fn damage(&self, damage: Damage) {
        let mut bytes = self.whole.clone();
        match damage {
            Damage::Exchange(i, j) => (0..2).for_each(|k| bytes.swap(i + k, j + k)),
            Damage::Flip(row) => {
                // The size of an entry is before it. One of these is below 128 bytes.
                let at = row / PAGE * PAGE + self.number::<2>(row);
                let is_leaf = bytes[row / PAGE * PAGE] == 0x0a;
                let at = if is_leaf { at } else { at + 4 };
                assert!(bytes[at] < 0x80);
                let last = at + usize::from(bytes[at]);
                bytes[last] ^= 1;
            }
        }
        for log in ["graph-wal", "graph-shm"] {
            _ = fs::remove_file(self.scratch.0.join(log));
        }
        fs::write(self.file(), bytes).unwrap();
    }
    /// Go on with a session of the damaged file and save it.
    fn go_on(&self, name: &str, act: Act) -> Result<(), Failed> {
        let (mut repo, sessions) = shelf(&self.file());
        let mut s = open(&repo, &sessions, name, act.options(), &self.store);
        act.run(&mut s, &self.graph());
        sessions.save(&mut repo, name, &mut s)
    }
    /// What a session says to whoever opens it now. None if it is refused.
    fn told(&self, name: &str) -> Option<Vec<(Option<u64>, Option<Pin>)>> {
        let (repo, sessions) = shelf(&self.file());
        let opened = sessions.open(&repo, name, Sums, &self.store, LIMITS);
        Some(answers(&mut opened.ok()??, &self.graph()))
    }
    fn forget(&self) {
        let (mut repo, sessions) = shelf(&self.file());
        sessions.forget_results(&mut repo).unwrap();
    }
    fn audit(&self, name: &str) -> Result<(), Failed> {
        let (repo, _) = shelf(&self.file());
        let mut db = Connection::open(self.file()).unwrap();
        let tx = db.transaction().unwrap();
        tables::audit(&tx, &repo.lineage(), name)
    }
    /// What each session says that never stopped, without and with an act.
    fn right(&self, number: usize, acts: &[Act]) -> Vec<(Option<u64>, Option<Pin>)> {
        let g = self.graph();
        let mut s = begun(number, &g);
        acts.iter().for_each(|act| act.run(&mut s, &g));
        answers(&mut s, &g)
    }
}
fn shelf(file: &Path) -> (Repository, Arc<Sessions<Bytes>>) {
    let mut repo = Repository::open(file, Durability::System).unwrap();
    let sessions = Sessions::of(&mut repo, Bytes, ROOMY).unwrap();
    (repo, Arc::new(sessions))
}
fn open(
    repo: &Repository,
    sessions: &Arc<Sessions<Bytes>>,
    name: &str,
    options: Options,
    store: &Store<'_>,
) -> Session<Sums> {
    let opened = sessions.open(repo, name, Sums, store, options);
    opened.unwrap().unwrap()
}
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
