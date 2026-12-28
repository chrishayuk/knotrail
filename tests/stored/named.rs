//! A repository with something in each table that names things, and ways to damage it.
#![allow(dead_code)]
use crate::{
    saved::{graph, observed, Bytes, Sums},
    stored::*,
};
use knotrail::{
    compute::{
        tables::{self, Failed, SessionRow},
        Session, Sessions,
    },
    ordered2::*,
    Pin,
};
use rusqlite::Connection;
use std::{fs, ops::Range, path::Path, sync::Arc};

pub const PUPIL: &str = "pupil";
pub const WHY: &str = "why";

pub fn note(kind: &str, text: &str) -> Note {
    let (kind, data) = (kind.into(), text.as_bytes().to_vec());
    Note { kind, data }
}
/// Two branches, a pack, segments, notes and a saved session.
pub struct Desk {
    pub sample: Sample,
    pub scratch: Scratch,
    /// What the session runs on.
    pub runs: Pin,
}
impl Desk {
    pub fn new(name: &str) -> Self {
        let (mut sample, scratch) = (Sample::new(), Scratch::new(name));
        let mut repo = sample.publish(&scratch.file());
        let runs = graph(&mut sample.store);
        repo.compact(&sample.store, &[runs], LIMIT).unwrap();
        repo.branch_at("runs", runs, &sample.store).unwrap();
        let notes = ["one", "two"].map(|text| note(WHY, text));
        repo.add_notes(&notes).unwrap();
        repo.add_notes(&[note("other", "three")]).unwrap();
        let desk = Self {
            sample,
            scratch,
            runs,
        };
        desk.save(&mut repo, PUPIL, &mut desk.session([1, 2]));
        desk
    }
    pub fn session<const N: usize>(&self, values: [u64; N]) -> Session<Sums> {
        observed(&Graph::open(&self.sample.store, self.runs).unwrap(), values)
    }
    pub fn save(&self, repo: &mut Repository, name: &str, session: &mut Session<Sums>) {
        let sessions = Arc::new(Sessions::of(repo, Bytes, 1 << 20).unwrap());
        sessions.save(repo, name, session).unwrap();
    }
    pub fn open(&self) -> Repository {
        quick(&self.scratch.file()).unwrap()
    }
    pub fn db(&self) -> Connection {
        Connection::open(self.scratch.file()).unwrap()
    }
    pub fn run(&self, sql: &str) {
        self.db().execute_batch(sql).unwrap();
    }
}
pub fn look(repo: &Repository, file: &Path, name: &str) -> Result<Option<SessionRow>, Failed> {
    let mut db = Connection::open(file).unwrap();
    let tx = db.transaction().unwrap();
    tables::look(&tx, &repo.lineage(), name)
}
pub fn damaged<T: std::fmt::Debug>(out: Result<T, Failure>) -> Damage {
    match out {
        Err(Failure::Damaged(part)) => part,
        other => panic!("{other:?}"),
    }
}
const PAGE: usize = 4096;
/// Where the first page of a table or an index is in the file.
pub fn page_of(file: &Path, name: &str) -> Range<usize> {
    let root = "SELECT rootpage FROM sqlite_schema WHERE name=?1";
    let db = Connection::open(file).unwrap();
    let root: i64 = db.query_row(root, [name], |r| r.get(0)).unwrap();
    let end = PAGE * usize::try_from(root).unwrap();
    end - PAGE..end
}
/// Exchange two rows on the only page of a table. All of them are there, so the sum
/// fits, but a search for one of them can go past it.
pub fn exchange(file: &Path, table: &str, (i, j): (usize, usize)) {
    /// Of a page that has no page below it. Behind it are the places of the rows.
    const HEADER: usize = 8;
    let place = page_of(file, table);
    let mut bytes = fs::read(file).unwrap();
    let page = &mut bytes[place];
    assert!(usize::from(page[4]) > j, "too few rows in {table}");
    for byte in 0..2 {
        page.swap(HEADER + 2 * i + byte, HEADER + 2 * j + byte);
    }
    fs::write(file, bytes).unwrap();
}
