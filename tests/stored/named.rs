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
/// Of a page that has no page below it. Behind it are the places of the rows.
const HEADER: usize = 8;
/// Put the rows on the only page of a table in this order of their old places.
pub fn reorder(file: &Path, table: &str, order: &[usize]) {
    let place = page_of(file, table);
    let mut bytes = fs::read(file).unwrap();
    let page = &mut bytes[place];
    assert_eq!(usize::from(page[4]), order.len(), "rows in {table}");
    let was = page[HEADER..][..2 * order.len()].to_vec();
    for (to, from) in order.iter().enumerate() {
        page[HEADER + 2 * to..][..2].copy_from_slice(&was[2 * from..][..2]);
    }
    fs::write(file, bytes).unwrap();
}
/// Give a row on the only page of a table another number below 128.
pub fn renumber(file: &Path, table: &str, row: usize, number: u8) {
    let place = page_of(file, table);
    let mut bytes = fs::read(file).unwrap();
    let page = &mut bytes[place];
    let at = u16::from_be_bytes([page[HEADER + 2 * row], page[HEADER + 2 * row + 1]]);
    // One byte says how long the row is, and the next one is its number.
    let at = usize::from(at);
    assert!(page[at] < 128 && page[at + 1] < 128);
    page[at + 1] = number;
    fs::write(file, bytes).unwrap();
}
/// Give a row on the only page of a table the content of another one that is as long. It
/// keeps its number.
pub fn copy_row(file: &Path, table: &str, from: usize, to: usize) {
    let place = page_of(file, table);
    let mut bytes = fs::read(file).unwrap();
    let page = &mut bytes[place];
    let [from, to] = [from, to].map(|row| {
        let at = u16::from_be_bytes([page[HEADER + 2 * row], page[HEADER + 2 * row + 1]]);
        usize::from(at)
    });
    let long = page[from];
    assert!(long < 128 && long == page[to]);
    page.copy_within(from + 2..from + 2 + usize::from(long), to + 2);
    fs::write(file, bytes).unwrap();
}
/// Of a page with pages below it. The number of the last one is at the end of it, the
/// others are at the beginning of the rows.
const INNER_HEADER: usize = 12;
fn child_places(page: &[u8]) -> Vec<usize> {
    const INNER_TABLE: u8 = 5;
    assert_eq!(page[0], INNER_TABLE, "no page below it");
    let rows = usize::from(u16::from_be_bytes([page[3], page[4]]));
    let place = |i| {
        let at = INNER_HEADER + 2 * i;
        usize::from(u16::from_be_bytes([page[at], page[at + 1]]))
    };
    (0..rows).map(place).chain([HEADER]).collect()
}
/// How many pages are right below the first one of a table.
pub fn children(file: &Path, table: &str) -> usize {
    let place = page_of(file, table);
    child_places(&fs::read(file).unwrap()[place]).len()
}
/// Exchange two of these pages, with all that is in them.
pub fn exchange_children(file: &Path, table: &str, (i, j): (usize, usize)) {
    let place = page_of(file, table);
    let mut bytes = fs::read(file).unwrap();
    let page = &mut bytes[place];
    let places = child_places(page);
    for byte in 0..4 {
        page.swap(places[i] + byte, places[j] + byte);
    }
    fs::write(file, bytes).unwrap();
}
/// Name the first of these pages in place of the second as well.
pub fn double_child(file: &Path, table: &str, (i, j): (usize, usize)) {
    let place = page_of(file, table);
    let mut bytes = fs::read(file).unwrap();
    let page = &mut bytes[place];
    let places = child_places(page);
    page.copy_within(places[i]..places[i] + 4, places[j]);
    fs::write(file, bytes).unwrap();
}
/// Name the last page of another table as the last one of this.
pub fn last_child_of_another(file: &Path, table: &str, other: &str) {
    let (place, from) = (page_of(file, table), page_of(file, other));
    let mut bytes = fs::read(file).unwrap();
    let last = |page: &[u8]| *child_places(page).last().unwrap();
    let (to, from) = (
        place.start + last(&bytes[place.clone()]),
        from.start + last(&bytes[from.clone()]),
    );
    bytes.copy_within(from..from + 4, to);
    fs::write(file, bytes).unwrap();
}
/// Put the first of these pages, with its rows alone, in the place of the one above it.
pub fn first_child_for_all(file: &Path, table: &str) {
    let place = page_of(file, table);
    let mut bytes = fs::read(file).unwrap();
    let at = place.start + child_places(&bytes[place.clone()])[0];
    let child = u32::from_be_bytes(bytes[at..at + 4].try_into().unwrap());
    let from = PAGE * (child as usize - 1);
    bytes.copy_within(from..from + PAGE, place.start);
    fs::write(file, bytes).unwrap();
}
/// Change one byte of a text on the only page of a table. Its index still has the old one.
pub fn change_text(file: &Path, table: &str, text: &str, byte: usize) {
    let place = page_of(file, table);
    let mut bytes = fs::read(file).unwrap();
    let page = &mut bytes[place];
    let mut found = page.windows(text.len()).enumerate();
    let at = found.find(|(_, part)| *part == text.as_bytes()).unwrap().0;
    page[at + byte] ^= 1;
    fs::write(file, bytes).unwrap();
}
/// How many rows are on the first page of a table or an index.
pub fn rows_on(file: &Path, name: &str) -> usize {
    let place = page_of(file, name);
    let page = &fs::read(file).unwrap()[place];
    u16::from_be_bytes([page[3], page[4]]).into()
}
/// Let a row on the only page of a table be there again in the place of another one.
pub fn double(file: &Path, table: &str, (i, j): (usize, usize)) {
    let place = page_of(file, table);
    let mut bytes = fs::read(file).unwrap();
    let from = HEADER + 2 * i;
    bytes[place].copy_within(from..from + 2, HEADER + 2 * j);
    fs::write(file, bytes).unwrap();
}
/// Exchange two rows on the only page of a table. All of them are there, so the sum
/// fits, but a search for one of them can go past it.
pub fn exchange(file: &Path, table: &str, (i, j): (usize, usize)) {
    let place = page_of(file, table);
    let mut bytes = fs::read(file).unwrap();
    let page = &mut bytes[place];
    assert!(usize::from(page[4]) > j, "too few rows in {table}");
    for byte in 0..2 {
        page.swap(HEADER + 2 * i + byte, HEADER + 2 * j + byte);
    }
    fs::write(file, bytes).unwrap();
}
