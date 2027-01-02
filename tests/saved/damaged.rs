//! Three sessions in one file, whose bytes a test changes behind the back of SQLite.
use crate::{
    desk::{Desk, NAME, OTHER, ROOMY},
    saved::{observed, Bytes, Sums, LIMITS, NODES},
    scratch::Scratch,
};
use knotrail::{
    compute::{
        tables::{self, Failed},
        Evaluation, Options, Session, Sessions,
    },
    ordered2::{Durability, Graph, Repository, Store},
    Id, Pin,
};
use rusqlite::Connection;
use std::{
    env, fs,
    path::{Path, PathBuf},
    sync::Arc,
};

pub const PAGE: usize = 4096;
/// Saved in this order, so the rows of the second lie between those of the others.
pub const NAMES: [&str; 3] = [NAME, OTHER, "third"];
pub const TICKS: u64 = 3;
/// How many exchanges are tried on each tree, spread over all of them.
pub const PAIRS: usize = 8;

/// What somebody does with a session that he opened.
#[derive(Clone, Copy, Debug)]
pub enum Act {
    /// Observe a tick and correct an earlier one.
    GoOn,
    /// Correct a tick and compute nothing, so that no new row takes the place of an old
    /// one.
    Doubt,
}
impl Act {
    pub fn options(self) -> Options {
        let evaluation = match self {
            Self::GoOn => Evaluation::Eager,
            Self::Doubt => Evaluation::OnDemand,
        };
        Options {
            evaluation,
            ..LIMITS
        }
    }
    pub fn run(self, s: &mut Session<Sums>, g: &Graph<'_>) {
        if let Self::GoOn = self {
            s.observe(g, [(1, 7)]).unwrap();
        }
        s.intervene(g, 1, 2, Some(50)).unwrap();
    }
}
/// Every value with its cause and the commit of its tick, and what waits.
pub type Answers = (Vec<(Option<u64>, Option<Pin>, Option<Pin>)>, Vec<Id>, Pin);
pub fn answers(s: &mut Session<Sums>, g: &Graph<'_>) -> Answers {
    s.settle(g).unwrap();
    let places = (0..s.ticks()).flat_map(|tick| (1..=NODES).map(move |id| (tick, id)));
    let answer = |(tick, id)| {
        let commit = s.revision_at(tick);
        (s.value(tick, id).copied(), s.cause(tick, id), commit)
    };
    let waiting = (0..s.ticks()).flat_map(|tick| s.pending(tick).map(|(id, _)| id));
    (
        places.map(answer).collect(),
        waiting.collect(),
        s.revision(),
    )
}
pub fn begun(name: usize, ticks: u64, g: &Graph<'_>) -> Session<Sums> {
    let first = 20 + 1000 * name as u64;
    observed(g, (0..ticks).map(|tick| first + tick))
}
#[derive(Clone, Copy, Debug)]
pub enum Damage {
    /// The places of two rows on their page.
    Exchange(usize, usize),
    /// One bit at the end of the row that this place names.
    Flip(usize),
    /// The first place says what the second does, so one row or page is named twice.
    Twice(usize, usize),
    /// A page that an inner page names, and the bit of its number that changes.
    Child(usize, u8),
    /// The kind of a page, so that SQLite calls it malformed.
    Break(usize),
}
/// Three sessions in one file, whose bytes can be changed.
pub struct Damaged {
    pub scratch: Scratch,
    pub store: Store<'static>,
    pub tip: Pin,
    pub whole: Vec<u8>,
    pub ticks: u64,
}
impl Damaged {
    pub fn new() -> Self {
        Self::of(NAMES.len(), TICKS)
    }
    /// The first of these sessions, with so many ticks.
    pub fn of(names: usize, ticks: u64) -> Self {
        let mut desk = Desk::new();
        let sessions = desk.sessions(ROOMY);
        for (number, name) in NAMES.iter().enumerate().take(names) {
            let mut s = begun(number, ticks, &desk.graph());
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
            ticks,
        }
    }
    pub fn file(&self) -> PathBuf {
        self.scratch.0.join("graph")
    }
    pub fn graph(&self) -> Graph<'_> {
        Graph::open(&self.store, self.tip).unwrap()
    }
    pub fn number<const N: usize>(&self, at: usize) -> usize {
        let bytes = self.whole[at..at + N].iter();
        bytes.fold(0, |number, byte| number << 8 | usize::from(*byte))
    }
    /// The two bytes that say where a row is, for every row of each page of a tree.
    pub fn pages(&self, tree: &str) -> Vec<Vec<usize>> {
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
    pub fn pairs(&self, tree: &str) -> Vec<(usize, usize)> {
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
    /// Every way to give a tree a page of another one, or one of its own twice.
    pub fn foreign(&self, tree: &str) -> Vec<Damage> {
        let mut all = vec![];
        for rows in self.pages(tree) {
            let Some(first) = rows.first() else {
                continue;
            };
            let page = first / PAGE * PAGE;
            for row in &rows[1..] {
                all.push(Damage::Twice(*first, *row));
            }
            if matches!(self.whole[page], 0x02 | 0x05) {
                let below = rows.iter().map(|row| page + self.number::<2>(*row));
                for at in below.chain([page + 8]) {
                    let bits = (0..8).filter(|bit| {
                        let to = self.number::<4>(at) ^ (1 << bit);
                        to > 1 && to <= self.whole.len() / PAGE
                    });
                    all.extend(bits.map(|bit| Damage::Child(at, bit)));
                }
            }
        }
        all
    }
    /// Every way to damage a tree that is tried.
    pub fn damages(&self, tree: &str) -> Vec<Damage> {
        let exchanged = self.pairs(tree).into_iter();
        let mut all: Vec<_> = exchanged.map(|(i, j)| Damage::Exchange(i, j)).collect();
        if self.is_index(tree) {
            let cells: Vec<usize> = self.pages(tree).concat();
            let step = cells.len().div_ceil(PAIRS);
            all.extend(cells.into_iter().step_by(step).map(Damage::Flip));
        }
        all
    }
    pub fn is_index(&self, tree: &str) -> bool {
        let db = Connection::open(self.file()).unwrap();
        let kind = "SELECT type='index' FROM sqlite_schema WHERE name=?1";
        db.query_row(kind, [tree], |r| r.get(0)).unwrap()
    }
    /// Write the file with two rows exchanged.
    pub fn exchange(&self, i: usize, j: usize) {
        self.damage(Damage::Exchange(i, j));
    }
    pub fn damage(&self, damage: Damage) {
        let bytes = self.with(damage);
        self.replace(&bytes);
    }
    /// Write the file with the rows of these places in this order.
    pub fn reorder(&self, places: &[usize], order: &[usize]) {
        let mut bytes = self.whole.clone();
        for (to, from) in places.iter().zip(order) {
            bytes[*to..][..2].copy_from_slice(&self.whole[places[*from]..][..2]);
        }
        self.replace(&bytes);
    }
    fn with(&self, damage: Damage) -> Vec<u8> {
        let mut bytes = self.whole.clone();
        match damage {
            Damage::Exchange(i, j) => (0..2).for_each(|k| bytes.swap(i + k, j + k)),
            Damage::Twice(i, j) => (0..2).for_each(|k| bytes[i + k] = bytes[j + k]),
            Damage::Child(at, bit) => bytes[at + 3] ^= 1 << bit,
            Damage::Break(page) => bytes[page] = 0,
            Damage::Flip(row) => {
                // The size of an entry is before it, in one byte or two.
                let at = row / PAGE * PAGE + self.number::<2>(row);
                let is_leaf = matches!(bytes[row / PAGE * PAGE], 0x0a | 0x0d);
                let at = if is_leaf { at } else { at + 4 };
                let (first, second) = (usize::from(bytes[at]), usize::from(bytes[at + 1]));
                let last = match first < 0x80 {
                    true => at + first,
                    false => at + 1 + ((first & 0x7f) << 7 | second),
                };
                bytes[last] ^= 1;
            }
        }
        bytes
    }
    fn replace(&self, bytes: &[u8]) {
        for log in ["graph-wal", "graph-shm"] {
            _ = fs::remove_file(self.scratch.0.join(log));
        }
        fs::write(self.file(), bytes).unwrap();
    }
    /// Go on with a session of the damaged file and save it.
    pub fn go_on(&self, name: &str, act: Act) -> Result<(), Failed> {
        let (mut repo, sessions) = shelf(&self.file());
        let mut s = open(&repo, &sessions, name, act.options(), &self.store);
        act.run(&mut s, &self.graph());
        sessions.save(&mut repo, name, &mut s)
    }
    /// What a session says to whoever opens it now. None if it is refused.
    pub fn told(&self, name: &str) -> Option<Answers> {
        let (repo, sessions) = shelf(&self.file());
        let opened = sessions.open(&repo, name, Sums, &self.store, LIMITS);
        Some(answers(&mut opened.ok()??, &self.graph()))
    }
    pub fn forget(&self) {
        let (mut repo, sessions) = shelf(&self.file());
        sessions.forget_results(&mut repo).unwrap();
    }
    pub fn audit(&self, name: &str) -> Result<(), Failed> {
        let (repo, _) = shelf(&self.file());
        let mut db = Connection::open(self.file()).unwrap();
        let tx = db.transaction().unwrap();
        tables::audit(&tx, &repo.lineage(), name).map(drop)
    }
    /// What each session says that never stopped, without and with an act.
    pub fn right(&self, number: usize, acts: &[Act]) -> Answers {
        let g = self.graph();
        let mut s = begun(number, self.ticks, &g);
        acts.iter().for_each(|act| act.run(&mut s, &g));
        answers(&mut s, &g)
    }
}
pub fn shelf(file: &Path) -> (Repository, Arc<Sessions<Bytes>>) {
    let mut repo = Repository::open(file, Durability::System).unwrap();
    let sessions = Sessions::of(&mut repo, Bytes, ROOMY).unwrap();
    (repo, Arc::new(sessions))
}
pub fn open(
    repo: &Repository,
    sessions: &Arc<Sessions<Bytes>>,
    name: &str,
    options: Options,
    store: &Store<'_>,
) -> Session<Sums> {
    let opened = sessions.open(repo, name, Sums, store, options);
    opened.unwrap().unwrap()
}
