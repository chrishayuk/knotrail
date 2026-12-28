//! Which pages of the file hold saved evidence, so that a save notices when it writes
//! over one.
//!
//! In a damaged file the list of free pages can name a page that is in use, or a tree can
//! name a page of another one. SQLite then writes over it and reports nothing. A save that
//! read the whole log and the whole list of sessions again would notice that. This finds it
//! by the pages that the save wrote.
//!
//! All of this is only memory. Whatever is not certain is said to be so, and then the
//! save reads everything.
use super::{
    frames::{Frames, Mark},
    sessions::Listed,
    sql,
};
use crate::Pin;
use rusqlite::Connection;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::File,
    io,
    ops::Range,
};

/// Every table with rows that a save must not write over unnoticed, **and the one place
/// where they are named.** With a new one here nothing compiles until it is said how its
/// rows are read from a page, and with what stands there in [`Stands`], how a save looks
/// for them again. A test compares this with the tables that a repository has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Table {
    Log,
    List,
}
impl Table {
    pub const ALL: [Self; 2] = [Self::Log, Self::List];
    pub fn name(self) -> &'static str {
        match self {
            Self::Log => "knotrail_log",
            Self::List => "knotrail_session",
        }
    }
    /// Whether it has row numbers. Then all rows stand on its leaves. In one without, some
    /// stand on the pages that lead to them.
    fn has_numbers(self) -> bool {
        match self {
            Self::Log => false,
            Self::List => true,
        }
    }
    /// What the beginning of a row says. None if this is no row of the table.
    fn stands(self, record: &[u8], number: Option<u64>) -> Option<Stands> {
        match self {
            Self::Log => entry(record),
            Self::List => listed(record, number? as i64),
        }
    }
}
/// What the first byte of a page says.
const INDEX_INNER: u8 = 2;
const INDEX_LEAF: u8 = 10;
const TABLE_LEAF: u8 = 13;
/// The type of a column that holds a digest, and the first ones of texts and blobs.
const DIGEST: u64 = 12 + 2 * 32;
const BLOB: u64 = 12;
const TEXT: u64 = 13;

/// A set of page numbers. Those of a log lie close together.
#[derive(Debug, Default)]
struct Pages(BTreeMap<u32, [u64; 4]>);
impl Pages {
    fn place(page: u32) -> (u32, usize, u64) {
        (page >> 8, (page >> 6 & 3) as usize, 1 << (page & 63))
    }
    fn add(&mut self, page: u32) {
        let (block, word, bit) = Self::place(page);
        self.0.entry(block).or_default()[word] |= bit;
    }
    fn take(&mut self, page: u32) {
        let (block, word, bit) = Self::place(page);
        if let Some(block) = self.0.get_mut(&block) {
            block[word] &= !bit;
        }
    }
    fn has(&self, page: u32) -> bool {
        let (block, word, bit) = Self::place(page);
        self.0
            .get(&block)
            .is_some_and(|block| block[word] & bit != 0)
    }
}
/// What stands on a page, and has to be found again after the page was written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Stands {
    /// An entry of a session.
    Entry { session: i64, number: u64 },
    /// The row of a session, and what it adds to the sum.
    Row { session: i64, row: Pin },
}
/// What the pages of a transaction say before it is committed.
pub(crate) enum Written {
    /// This stood on the pages that it wrote, and each has to be found again.
    Over(Vec<Stands>),
    /// It wrote a page of a log or of the list of which nobody knows what stood there.
    Unread,
    /// It wrote over a page that is only ever written once, or nothing is known.
    Unsure,
}
/// The pages of the logs and of the list of sessions, as of the last transaction.
#[derive(Debug)]
pub(super) struct Map {
    /// Made in a transaction that is not committed yet, so it has the pages of that already.
    pub is_new: bool,
    mark: Mark,
    schema: i64,
    /// Those that go on with an entry or a row, and those that only lead to rows. No save
    /// writes them again, but for a list that gets longer.
    held: Pages,
    /// Pages of the trees of which nobody has seen yet what stands on them.
    unread: Pages,
    stands: BTreeMap<u32, Vec<Stands>>,
}
/// Why there is no map.
pub(super) enum Unmapped {
    /// The two tables have more pages than were allowed.
    TooMany,
    /// It cannot be made here.
    Never,
}
fn schema(db: &Connection) -> rusqlite::Result<i64> {
    db.query_row(sql::SCHEMA_VERSION, [], |r| r.get(0))
}
fn page_size(db: &Connection) -> rusqlite::Result<usize> {
    db.query_row(sql::PAGE_SIZE, [], |r| r.get::<_, i64>(0))
        .map(|size| size as usize)
}
impl Map {
    /// Ask SQLite for the pages of the two tables, for at most so many. It reads each of
    /// them. Returns how many there are too. Ask this in a transaction, after everything was
    /// written and read again.
    pub fn new(db: &Connection, log: &File, most: u64) -> Result<(Self, u64), Unmapped> {
        let never = |_| Unmapped::Never;
        let is_known: bool = db
            .query_row(sql::HAS_PLAIN_PAGES, [], |r| r.get(0))
            .map_err(never)?;
        let size = page_size(db).map_err(never)?;
        if !is_known {
            return Err(Unmapped::Never);
        }
        // Only then the log is certain to have a head, and the one of this transaction.
        db.cache_flush().map_err(never)?;
        let mark = || {
            let frames = Frames::of(log, size)?;
            let end = |frames: Frames<'_>| frames.committed(&frames.begin(), false, |_, _| {});
            frames.map(end).transpose()
        };
        let mark = mark().ok().flatten().ok_or(Unmapped::Never)?;
        let mut map = Self {
            is_new: true,
            mark,
            schema: schema(db).map_err(never)?,
            held: Pages::default(),
            unread: Pages::default(),
            stands: BTreeMap::new(),
        };
        let mut count = 0;
        for table in Table::ALL {
            let mut find = db.prepare_cached(sql::PAGES_OF).map_err(never)?;
            let mut rows = find.query([table.name()]).map_err(never)?;
            while let Some(r) = rows.next().map_err(never)? {
                count += 1;
                if count > most {
                    return Err(Unmapped::TooMany);
                }
                let page = r.get(0).map_err(never)?;
                let kind = r.get_ref(1).map_err(never)?;
                match kind.as_str().unwrap_or_default() {
                    "leaf" => map.unread.add(page),
                    "internal" if !table.has_numbers() => map.unread.add(page),
                    "internal" | "overflow" => map.held.add(page),
                    _ => return Err(Unmapped::Never),
                }
            }
        }
        Ok((map, count))
    }
    /// Look at what this connection has committed since. Nobody else did, or the map is
    /// not asked. Whether it still holds.
    pub fn go_on(&mut self, db: &Connection, log: &File) -> bool {
        let look = || -> Option<(Mark, bool)> {
            if schema(db).ok()? != self.schema {
                return None;
            }
            let Some(frames) = Frames::of(log, page_size(db).ok()?).ok()? else {
                // It was emptied.
                return Some((self.mark, true));
            };
            let mut is_apart = true;
            let from = frames.after(&self.mark);
            let mark = frames.committed(&from, false, |page, _| is_apart &= self.is_other(page));
            Some((mark.ok()?, is_apart))
        };
        let Some((mark, is_apart)) = look() else {
            return false;
        };
        self.mark = mark;
        is_apart
    }
    fn is_other(&self, page: u32) -> bool {
        !self.held.has(page) && !self.unread.has(page) && !self.stands.contains_key(&page)
    }
    /// What this transaction writes over, as the last thing before it is committed.
    pub fn written(&self, db: &Connection, log: &File) -> Written {
        let look = || -> Option<Written> {
            // A page that a statement still uses would be left out.
            db.cache_flush().ok()?;
            if db.is_busy() || schema(db).ok()? != self.schema {
                return None;
            }
            let frames = Frames::of(log, page_size(db).ok()?).ok()??;
            let numbers = frames.numbers(&frames.after(&self.mark)).ok()?;
            let numbers = BTreeSet::from_iter(numbers);
            if numbers.iter().any(|page| self.held.has(*page)) {
                return None;
            }
            if numbers.iter().any(|page| self.unread.has(*page)) {
                return Some(Written::Unread);
            }
            let stood = numbers.iter().filter_map(|page| self.stands.get(page));
            Some(Written::Over(stood.flatten().cloned().collect()))
        };
        look().unwrap_or(Written::Unsure)
    }
    /// Take over the pages of the transaction that was just committed, which added these
    /// entries to a session. Whether the map still holds.
    pub fn take_over(
        &mut self,
        db: &Connection,
        log: &File,
        session: i64,
        entries: &Range<u64>,
    ) -> bool {
        let take = || -> io::Result<Option<(Mark, Taken)>> {
            let Ok(size) = page_size(db) else {
                return Ok(None);
            };
            let Some(frames) = Frames::of(log, size)? else {
                return Ok(None);
            };
            let (from, mut taken) = (frames.after(&self.mark), Taken::new());
            let mark = frames.committed(&from, true, |number, bytes| {
                // The last one of a number is what counts.
                taken.insert(number, (page_number(bytes, 0), cells(number, bytes)));
            })?;
            Ok((mark != from).then_some((mark, taken)))
        };
        let Ok(Some((mark, taken))) = take() else {
            return false;
        };
        self.mark = mark;
        let is_whole = self.add_all(taken, session, entries).is_some();
        self.is_new = false;
        is_whole
    }
    fn add_all(&mut self, mut pages: Taken, session: i64, entries: &Range<u64>) -> Option<()> {
        let mut found = BTreeSet::new();
        let next: BTreeMap<u32, Option<u32>> = pages
            .iter()
            .map(|(page, (next, _))| (*page, *next))
            .collect();
        // A page of ours that cannot be read any more. Those that something new goes on with
        // are not ours yet.
        let is_right = |page| self.is_other(page) || (self.is_new && self.held.has(page));
        let mut strange = pages.iter().filter(|(_, (_, cells))| cells.is_none());
        if !strange.all(|(page, _)| is_right(*page)) {
            return None;
        }
        for (page, (_, cells)) in &mut pages {
            let Some(cells) = cells.take() else {
                continue;
            };
            for more in cells.iter().filter_map(|cell| cell.more) {
                if self.held.has(more) {
                    continue;
                }
                let mut more = more;
                while more != 0 {
                    // Each was written with the cell that names it, and only for that.
                    if self.held.has(more) {
                        return None;
                    }
                    self.held.add(more);
                    more = (*next.get(&more)?)?;
                }
            }
            self.unread.take(*page);
            let stands = Vec::from_iter(cells.into_iter().map(|cell| cell.stands));
            let of = |one: &Stands| match one {
                Stands::Entry {
                    session: of,
                    number,
                } if *of == session => Some(*number),
                _ => None,
            };
            found.extend(stands.iter().filter_map(of).filter(|n| entries.contains(n)));
            self.stands.insert(*page, stands);
        }
        // If one is missing, not every page was seen.
        (found.len() as u64 == entries.end - entries.start).then_some(())
    }
}
/// The first number on each page, which leads on if it goes on with something, and what
/// stands there if it is a page of a log or of the list.
type Taken = BTreeMap<u32, (Option<u32>, Option<Vec<Cell>>)>;
fn page_number(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(bytes.get(at..at + 4)?.try_into().ok()?))
}
fn short(bytes: &[u8], at: usize) -> Option<usize> {
    Some(u16::from_be_bytes(bytes.get(at..at + 2)?.try_into().ok()?).into())
}
fn varint(bytes: &[u8], at: &mut usize) -> Option<u64> {
    let mut number = 0;
    for i in 0..9 {
        let byte = u64::from(*bytes.get(*at)?);
        *at += 1;
        if i == 8 {
            return Some(number << 8 | byte);
        }
        number = number << 7 | byte & 0x7f;
        if byte < 0x80 {
            break;
        }
    }
    Some(number)
}
fn integer(bytes: &[u8], kind: u64, at: &mut usize) -> Option<i64> {
    let size = match kind {
        8 | 9 => return Some(kind as i64 - 8),
        1..=4 => kind as usize,
        5 => 6,
        6 => 8,
        _ => return None,
    };
    let all = bytes.get(*at..*at + size)?;
    *at += size;
    let sign = i64::from(all[0] as i8 >> 7);
    Some(all.iter().fold(sign, |n, byte| n << 8 | i64::from(*byte)))
}
/// A cell of a page.
struct Cell {
    stands: Stands,
    /// The page on which it goes on.
    more: Option<u32>,
}
/// What stands on a page of one of these tables. None if this is another page, or if
/// something on it is not understood.
fn cells(number: u32, page: &[u8]) -> Option<Vec<Cell>> {
    // A page does not say to which table it belongs, but its rows do.
    let mut found = Table::ALL.into_iter();
    found.find_map(|table| cells_of(table, number, page))
}
fn cells_of(table: Table, number: u32, page: &[u8]) -> Option<Vec<Cell>> {
    // The file begins with a head of its own.
    if number == 1 {
        return None;
    }
    let kind = *page.first()?;
    let head = match (kind, table.has_numbers()) {
        (INDEX_LEAF, false) | (TABLE_LEAF, true) => 8,
        (INDEX_INNER, false) => 12,
        _ => return None,
    };
    let count = short(page, 3)?;
    let mut all = Vec::with_capacity(count);
    for i in 0..count {
        let mut at = short(page, head + 2 * i)?;
        if kind == INDEX_INNER {
            at += 4;
        }
        all.push(cell(page, table, at)?);
    }
    (!all.is_empty()).then_some(all)
}
fn cell(page: &[u8], table: Table, mut at: usize) -> Option<Cell> {
    let is_row = table.has_numbers();
    let size = varint(page, &mut at)? as usize;
    let row = match is_row {
        true => Some(varint(page, &mut at)?),
        false => None,
    };
    // How much of it stands here. The last four bytes of a page are used too.
    let most = match is_row {
        true => page.len() - 35,
        false => (page.len() - 12) * 64 / 255 - 23,
    };
    let least = (page.len() - 12) * 32 / 255 - 23;
    let here = match size <= most {
        true => size,
        false => {
            let here = least + (size - least) % (page.len() - 4);
            if here <= most {
                here
            } else {
                least
            }
        }
    };
    let start = at;
    let more = match here < size {
        true => Some(page_number(page, start + here)?),
        false => None,
    };
    let record = page.get(start..start + here)?;
    let stands = table.stands(record, row)?;
    Some(Cell { stands, more })
}
fn kinds<const N: usize>(record: &[u8]) -> Option<([u64; N], usize)> {
    let mut at = 0;
    let end = varint(record, &mut at)? as usize;
    let mut kinds = [0; N];
    for kind in &mut kinds {
        *kind = varint(record, &mut at)?;
    }
    (at == end).then_some((kinds, end))
}
/// Session, number, digest and the entry, which begins with its number.
fn entry(record: &[u8]) -> Option<Stands> {
    let ([session, number, digest, entry], mut at) = kinds(record)?;
    if digest != DIGEST || entry < BLOB || entry % 2 != 0 {
        return None;
    }
    let session = integer(record, session, &mut at)?;
    let number = integer(record, number, &mut at)? as u64;
    let begins = record.get(at + 32..at + 40)?;
    let is_entry = u64::from_le_bytes(begins.try_into().ok()?) == number;
    is_entry.then_some(Stands::Entry { session, number })
}
/// Nothing in the place of the number, then name, format, digest and content.
fn listed(record: &[u8], id: i64) -> Option<Stands> {
    let ([none, name, format, digest, content], mut at) = kinds(record)?;
    if none != 0 || name < TEXT || name % 2 == 0 || digest != DIGEST || content < BLOB {
        return None;
    }
    let size = (name - TEXT) as usize / 2;
    let name = String::from_utf8(record.get(at..at + size)?.to_vec()).ok()?;
    at += size;
    let format = integer(record, format, &mut at)?;
    let digest: Pin = record.get(at..at + 32)?.try_into().ok()?;
    let row = Listed {
        id,
        name,
        format,
        digest,
    };
    Some(Stands::Row {
        session: id,
        row: row.row(),
    })
}
