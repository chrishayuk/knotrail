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
    owners::{Names, Owners, Wrote},
    sessions::Listed,
    sql,
};
use crate::{pin, Pin};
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
    /// Whether a row stays as it is once it was saved.
    fn is_kept(self) -> bool {
        match self {
            Self::Log => true,
            Self::List => false,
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
/// Where the first page says how many bytes of each no row may take.
const KEPT_FREE: usize = 20;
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
pub(crate) struct Written {
    /// This stood on the pages that it wrote, and each has to be found again.
    pub over: Vec<Stands>,
    /// What stands now on each page of which nobody knows what stood there.
    pub unread: Vec<Vec<Stands>>,
    pub sight: Sight,
    /// **A page of any table can have two owners now,** or nobody knows. Only the check of
    /// the whole file says whether that is so.
    pub is_strange: bool,
}
impl Written {
    pub const UNSURE: Self = Self {
        over: vec![],
        unread: vec![],
        sight: Sight::Unsure,
        is_strange: true,
    };
    /// A table was made while nothing was known of the pages.
    pub const TABLE: Self = Self {
        over: vec![],
        unread: vec![],
        sight: Sight::Unread,
        is_strange: true,
    };
}
/// How much is known of the pages that a transaction wrote. The later one costs more.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Sight {
    /// What stood on all of them.
    Clear,
    /// One is a page of a log or of the list of which nobody knows what stood there.
    Unread,
    /// One only leads to rows of the list or goes on with one, or nothing is known.
    Unsure,
    /// One goes on with an entry, and such a page is written only once. Or it was a page of a
    /// log or of the list and is none now. **Something that was saved can be gone, of any
    /// session.**
    Harmed,
}
/// The pages of the logs and of the list of sessions, as of the last transaction.
#[derive(Debug)]
pub(super) struct Map {
    /// Made in a transaction that is not committed yet, so it has the pages of that already.
    pub is_new: bool,
    mark: Mark,
    schema: i64,
    /// Those that go on with an entry. No save writes them again.
    held: Pages,
    /// Those that only lead to rows of the list or go on with one. A save writes them again
    /// if the list gets longer.
    leads: Pages,
    /// Pages of the trees of which nobody has seen yet what stands on them.
    unread: Pages,
    stands: BTreeMap<u32, Vec<Stands>>,
    /// Those of all pages in use.
    owners: Owners,
    /// Frames that lay behind the mark when this transaction began.
    left: BTreeMap<u64, Pin>,
    /// Whether there were free pages then.
    had_free: bool,
}
/// What was committed behind the mark of a map.
struct Since {
    end: Mark,
    is_nothing: bool,
    /// The log did not begin anew.
    is_same_log: bool,
    /// Nothing of the map was written.
    is_apart: bool,
    wrote: Wrote,
}
/// Why there is no map.
pub(super) enum Unmapped {
    /// There are more pages than were allowed.
    TooMany,
    /// A page has two owners.
    Twice,
    /// It cannot be made here.
    Never,
}
pub(super) fn schema(db: &Connection) -> rusqlite::Result<i64> {
    db.query_row(sql::SCHEMA_VERSION, [], |r| r.get(0))
}
fn page_size(db: &Connection) -> rusqlite::Result<usize> {
    db.query_row(sql::PAGE_SIZE, [], |r| r.get::<_, i64>(0))
        .map(|size| size as usize)
}
impl Map {
    /// Ask SQLite for the pages of all tables, for at most so many. It reads each of them.
    /// Returns how many there are too. Ask this in a transaction, after everything was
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
            let end = |frames: Frames<'_>| frames.committed(&frames.begin(), false, |_, _, _| {});
            frames.map(end).transpose()
        };
        let mark = mark().ok().flatten().ok_or(Unmapped::Never)?;
        let mut map = Self {
            is_new: true,
            mark,
            schema: schema(db).map_err(never)?,
            held: Pages::default(),
            leads: Pages::default(),
            unread: Pages::default(),
            stands: BTreeMap::new(),
            owners: Owners::default(),
            left: BTreeMap::new(),
            had_free: true,
        };
        let mut count = 0;
        for (name, root) in trees(db).map_err(never)? {
            map.owners.add_root(root);
            let table = Table::ALL.into_iter().find(|table| table.name() == name);
            let mut find = db.prepare_cached(sql::PAGES_OF).map_err(never)?;
            let mut rows = find.query([&name]).map_err(never)?;
            let mut way = Way::default();
            while let Some(r) = rows.next().map_err(never)? {
                count += 1;
                if count > most {
                    return Err(Unmapped::TooMany);
                }
                let page = r.get(0).map_err(never)?;
                let kind: String = r.get(1).map_err(never)?;
                let by = way.to(r.get(2).map_err(never)?, page);
                let is_free = by.is_none_or(|by| map.owners.add(page, by, kind == "overflow"));
                if !is_free || by.is_none() != (page == root) {
                    return Err(Unmapped::Twice);
                }
                let Some(table) = table else { continue };
                match kind.as_str() {
                    "leaf" => map.unread.add(page),
                    "internal" if !table.has_numbers() => map.unread.add(page),
                    "overflow" if table.is_kept() => map.held.add(page),
                    "internal" | "overflow" => map.leads.add(page),
                    _ => return Err(Unmapped::Never),
                }
            }
        }
        Ok((map, count))
    }
    /// Look at what this connection has just committed. Nobody else did, or the map is not
    /// asked. Whether it still holds. A commit that is not found changed nothing, unless this
    /// is another log: somebody can have emptied the one that had it.
    pub fn go_on(&mut self, db: &Connection, log: &File) -> bool {
        let Some(since) = self.since(db, log) else {
            return false;
        };
        self.mark = since.end;
        self.owners.take_over(&since.wrote);
        since.is_apart && (since.is_same_log || !since.is_nothing)
    }
    /// Whether nothing was committed since the last look. **If something was, nobody knows
    /// what it is,** for example a commit that failed after it was written. The next
    /// transaction writes over that, and so in front of where the log would be read on.
    ///
    /// Ask this at the beginning of a transaction, which can then be told from what lies
    /// there already.
    pub fn is_current(&mut self, db: &Connection, log: &File) -> bool {
        self.is_same(db, log) && self.begin(db, log).is_some()
    }
    fn begin(&mut self, db: &Connection, log: &File) -> Option<()> {
        let frames = Frames::of(log, page_size(db).ok()?).ok()?;
        let left = frames.map(|frames| frames.left(&frames.after(&self.mark)));
        self.left = left.transpose().ok()?.unwrap_or_default();
        let free = db.query_row(sql::FREE_PAGES, [], |r| r.get::<_, i64>(0));
        self.had_free = free.ok()? > 0;
        Some(())
    }
    fn is_same(&self, db: &Connection, log: &File) -> bool {
        // Nothing can be found in an empty one. Everything in it is in the database.
        let is_empty = log.metadata().is_ok_and(|log| log.len() == 0);
        match is_empty {
            true => schema(db).is_ok_and(|schema| schema == self.schema),
            false => self.since(db, log).is_some_and(|since| since.is_nothing),
        }
    }
    fn since(&self, db: &Connection, log: &File) -> Option<Since> {
        if schema(db).ok()? != self.schema {
            return None;
        }
        let frames = Frames::of(log, page_size(db).ok()?).ok()??;
        let (mut waiting, mut wrote) = (BTreeMap::new(), Wrote::default());
        let from = frames.after(&self.mark);
        let mut is_plain = true;
        let look = |page, bytes: &[u8], is_last| {
            is_plain &= is_full(page, bytes);
            waiting.insert(page, Names::of(page, bytes));
            if is_last {
                wrote.pages.append(&mut waiting);
            }
        };
        let end = frames.committed(&from, false, look).ok()?;
        if !is_plain {
            return None;
        }
        Some(Since {
            end,
            is_nothing: end == from,
            is_same_log: from == self.mark,
            is_apart: wrote.pages.keys().all(|page| self.is_other(*page)),
            wrote,
        })
    }
    fn is_other(&self, page: u32) -> bool {
        !self.goes_on(page) && !self.unread.has(page) && !self.stands.contains_key(&page)
    }
    fn goes_on(&self, page: u32) -> bool {
        self.held.has(page) || self.leads.has(page)
    }
    /// What a frame behind the log says, and whether it lay there before.
    fn take_down(&self, wrote: &mut Wrote, page: u32, frame: u64, bytes: &[u8]) {
        wrote.pages.insert(page, Names::of(page, bytes));
        if self.left.get(&frame) == Some(&pin(bytes)) {
            wrote.doubtful.insert(page);
        }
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
            let pages = frames.numbers(&frames.after(&self.mark)).ok()?;
            let over = pages.keys().filter_map(|page| self.stands.get(page));
            let over = over.flatten().cloned().collect();
            let (mut sight, mut unread) = (Sight::Clear, vec![]);
            let mut wrote = Wrote {
                had_free: self.had_free,
                last: db.query_row(sql::ALL_PAGES, [], |r| r.get(0)).ok()?,
                ..Wrote::default()
            };
            for (page, frame) in &pages {
                let bytes = frames.content(*frame).ok()?;
                self.take_down(&mut wrote, *page, *frame, &bytes);
                let now = if self.held.has(*page) {
                    Sight::Harmed
                } else if self.leads.has(*page) {
                    Sight::Unsure
                } else if !self.unread.has(*page) {
                    Sight::Clear
                } else if let Some(cells) = cells(*page, &bytes) {
                    unread.push(cells.into_iter().map(|cell| cell.stands).collect());
                    Sight::Unread
                } else {
                    Sight::Harmed
                };
                sight = sight.max(now);
            }
            Some(Written {
                over,
                unread,
                sight,
                is_strange: self.owners.is_strange(&wrote),
            })
        };
        look().unwrap_or(Written::UNSURE)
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
        let take = || -> io::Result<Option<(Mark, Taken, Wrote)>> {
            let Ok(size) = page_size(db) else {
                return Ok(None);
            };
            let Some(frames) = Frames::of(log, size)? else {
                return Ok(None);
            };
            let (from, mut taken) = (frames.after(&self.mark), Taken::new());
            let mut is_plain = true;
            let mut wrote = Wrote::default();
            let mark = frames.committed(&from, true, |number, bytes, _| {
                is_plain &= is_full(number, bytes);
                // The last one of a number is what counts.
                taken.insert(number, (page_number(bytes, 0), cells(number, bytes)));
                wrote.pages.insert(number, Names::of(number, bytes));
            })?;
            Ok((is_plain && mark != from).then_some((mark, taken, wrote)))
        };
        let Ok(Some((mark, taken, wrote))) = take() else {
            return false;
        };
        self.mark = mark;
        self.owners.take_over(&wrote);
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
        let is_right = |page| self.is_other(page) || (self.is_new && self.goes_on(page));
        let mut strange = pages.iter().filter(|(_, (_, cells))| cells.is_none());
        if !strange.all(|(page, _)| is_right(*page)) {
            return None;
        }
        for (page, (_, cells)) in &mut pages {
            let Some(cells) = cells.take() else {
                continue;
            };
            for cell in &cells {
                let Some(mut more) = cell.more.filter(|more| !self.goes_on(*more)) else {
                    continue;
                };
                while more != 0 {
                    // Each was written with the cell that names it, and only for that.
                    if self.goes_on(more) {
                        return None;
                    }
                    match cell.stands {
                        Stands::Entry { .. } => self.held.add(more),
                        Stands::Row { .. } => self.leads.add(more),
                    }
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
/// Whether rows can take all of a page. The first page of the file says so. If each keeps
/// some bytes for something else, nothing here knows where a row goes on.
fn is_full(page: u32, bytes: &[u8]) -> bool {
    page != 1 || bytes.get(KEPT_FREE) == Some(&0)
}
/// Every tree of the file, with its first page.
fn trees(db: &Connection) -> rusqlite::Result<Vec<(String, u32)>> {
    let mut find = db.prepare_cached(sql::TREES)?;
    let all = find.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
    all.collect()
}
/// The way from the first page of a tree to one of its pages, as SQLite names it: `/`, then
/// `/01c/` for a page below it, and `/01c/00a+000002` for the third page on which a row of
/// that one goes on. The pages come in this order.
#[derive(Default)]
struct Way(Vec<(String, u32)>);
impl Way {
    /// Go to the next page. Returns the one that names it, or none for the first.
    fn to(&mut self, path: String, page: u32) -> Option<u32> {
        let row = path.split_once('+').map(|(row, _)| row.to_owned());
        let is_above = |one: &str| match &row {
            // The page of the row, or the one before on which it goes on.
            Some(row) if one.contains('+') => one.split_once('+').is_some_and(|(of, _)| of == row),
            _ => !one.contains('+') && path.starts_with(one),
        };
        while self.0.last().is_some_and(|(one, _)| !is_above(one)) {
            self.0.pop();
        }
        let by = self.0.last().map(|(_, by)| *by);
        self.0.push((path, page));
        by
    }
}
pub(super) fn page_number(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(bytes.get(at..at + 4)?.try_into().ok()?))
}
pub(super) fn short(bytes: &[u8], at: usize) -> Option<usize> {
    Some(u16::from_be_bytes(bytes.get(at..at + 2)?.try_into().ok()?).into())
}
pub(super) fn varint(bytes: &[u8], at: &mut usize) -> Option<u64> {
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
/// How much of a row stands on its page, or on that of an index. The last four bytes of a
/// page are used too.
pub(super) fn on_page(page: usize, size: usize, is_row: bool) -> usize {
    let most = match is_row {
        true => page - 35,
        false => (page - 12) * 64 / 255 - 23,
    };
    if size <= most {
        return size;
    }
    let least = (page - 12) * 32 / 255 - 23;
    let here = least + (size - least) % (page - 4);
    if here <= most {
        here
    } else {
        least
    }
}
fn cell(page: &[u8], table: Table, mut at: usize) -> Option<Cell> {
    let is_row = table.has_numbers();
    let size = varint(page, &mut at)? as usize;
    let row = match is_row {
        true => Some(varint(page, &mut at)?),
        false => None,
    };
    let here = on_page(page.len(), size, is_row);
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

#[cfg(test)]
mod tests {
    use super::*;
    use rusqlite::params;
    use std::{env, fs, process};

    /// The owners are always those that a new map finds, and on a sound file nothing looks
    /// strange. Only what was taken back can, since its frames stay behind the log until
    /// others are written over them. Every table here is one that only the owners know.
    #[test]
    fn every_page_keeps_the_one_owner_that_sqlite_gives_it() {
        let mut dice = 7_u64;
        let mut dice = |n: u64| {
            dice = dice.wrapping_mul(6_364_136_223_846_793_005);
            dice = dice.wrapping_add(1_442_695_040_888_963_407);
            (dice >> 33) % n
        };
        let (mut asked, mut strange, mut pages) = ([0; 2], [0; 2], 0);
        for seed in 0..12 {
            let takes_back = seed % 3 == 0;
            let dir = env::temp_dir().join(format!("knotrail-owners-{}-{seed}", process::id()));
            fs::create_dir(&dir).unwrap();
            let db = Connection::open(dir.join("db")).unwrap();
            db.execute_batch(
                "PRAGMA journal_mode=WAL;
                 CREATE TABLE a(k INTEGER PRIMARY KEY, x BLOB) WITHOUT ROWID;
                 CREATE TABLE b(k INTEGER PRIMARY KEY, x BLOB, y BLOB UNIQUE);",
            )
            .unwrap();
            let cache = if seed % 2 == 0 { 6 } else { -2000 };
            db.pragma_update(None, "cache_size", cache).unwrap();
            let log = File::open(dir.join("db-wal")).unwrap();
            let other = Connection::open(dir.join("db")).unwrap();
            let begin = || db.execute_batch("BEGIN IMMEDIATE").unwrap();
            let commit = || db.execute_batch("COMMIT").unwrap();
            db.execute("INSERT INTO a VALUES(0,1)", []).unwrap();
            let new = || match Map::new(&db, &log, 1 << 20) {
                Ok((map, count)) => (map, count),
                Err(_) => panic!("no map"),
            };
            let mut map = new().0;
            for turn in 0..60 {
                begin();
                assert!(map.is_current(&db, &log));
                for step in 0..1 + dice(if turn % 9 == 8 { 400 } else { 12 }) {
                    let table = ["a", "b"][dice(2) as usize];
                    let size = [20, 900, 3000, 9000, 40_000][dice(5) as usize];
                    let key = dice(400) as i64;
                    // Zeros at the beginning look like the end of a list of free pages.
                    let mut value = vec![0_u8; size];
                    value[size - 8..].copy_from_slice(&(turn * 1000 + step).to_le_bytes());
                    let y = if table == "b" { ",y" } else { "" };
                    let z = if table == "b" { ",?2" } else { "" };
                    let put = format!("INSERT OR REPLACE INTO {table}(k,x{y}) VALUES(?1,?2{z})");
                    let set = format!("UPDATE {table} SET x=zeroblob(length(x)) WHERE k=?1");
                    let drop = format!("DELETE FROM {table} WHERE k BETWEEN ?1 AND ?1+?2");
                    let is_undone = takes_back && dice(10) == 0;
                    if is_undone {
                        db.execute_batch("SAVEPOINT s").unwrap();
                    }
                    match dice(8) {
                        0 => db.execute(&drop, params![key, 60]).unwrap(),
                        1 | 2 => db.execute(&set, [key]).unwrap(),
                        _ => db.execute(&put, params![key, value]).unwrap(),
                    };
                    if is_undone {
                        db.execute_batch("ROLLBACK TO s; RELEASE s").unwrap();
                    }
                }
                asked[usize::from(takes_back)] += 1;
                let is_strange = map.written(&db, &log).is_strange;
                strange[usize::from(takes_back)] += u32::from(is_strange);
                if takes_back && dice(8) == 0 {
                    db.execute_batch("ROLLBACK").unwrap();
                    assert!(map.is_current(&db, &log));
                    continue;
                }
                commit();
                assert!(map.go_on(&db, &log));
                if dice(6) == 0 {
                    let how = ["PASSIVE", "RESTART", "TRUNCATE"][dice(3) as usize];
                    let sql = format!("PRAGMA wal_checkpoint({how})");
                    other.query_row(&sql, [], |_| Ok(())).unwrap();
                    // The log has a head again only after something is written.
                    db.execute("INSERT OR REPLACE INTO a VALUES(0,randomblob(9))", [])
                        .unwrap();
                    assert!(map.go_on(&db, &log));
                }
                let (now, _) = new();
                let last: u32 = db.query_row("PRAGMA page_count", [], |r| r.get(0)).unwrap();
                for page in 1..=last {
                    let by = now.owners.owner(page);
                    // Of a free one it can still say who had it.
                    if by != 0 {
                        pages += 1;
                        assert_eq!(map.owners.owner(page), by, "{seed} {turn} {page}");
                    }
                }
            }
            drop((db, other));
            fs::remove_dir_all(&dir).unwrap();
        }
        println!("{asked:?} transactions, {strange:?} strange, {pages} owners compared");
        assert_eq!(strange[0], 0);
    }

    const DESK: &str = "PRAGMA journal_mode=WAL;
        CREATE TABLE knotrail_log(session INTEGER NOT NULL, number INTEGER NOT NULL,
            digest BLOB NOT NULL, entry BLOB NOT NULL, PRIMARY KEY(session,number)) WITHOUT ROWID;
        CREATE TABLE knotrail_session(id INTEGER PRIMARY KEY, name TEXT);
        CREATE TABLE other(k INTEGER PRIMARY KEY, x);";
    fn add(db: &Connection, number: u64) {
        let mut entry = number.to_le_bytes().to_vec();
        entry.resize(9000, number as u8 + 1);
        let sql = "INSERT INTO knotrail_log VALUES(1,?1,randomblob(32),?2)";
        db.execute(sql, params![number as i64, entry]).unwrap();
    }
    /// A database with a log of eight long entries, and a map of it.
    fn desk(name: &str) -> (std::path::PathBuf, Connection, File, Map) {
        let dir = env::temp_dir().join(format!("knotrail-{name}-{}", process::id()));
        fs::create_dir(&dir).unwrap();
        let db = Connection::open(dir.join("db")).unwrap();
        db.execute_batch(DESK).unwrap();
        (0..8).for_each(|number| add(&db, number));
        let log = File::open(dir.join("db-wal")).unwrap();
        let Ok((map, _)) = Map::new(&db, &log, 999) else {
            panic!("no map");
        };
        (dir, db, log, map)
    }
    /// Write over the pages on which an entry goes on, and say what the map sees.
    fn write_over(db: &Connection, log: &File, map: &mut Map, number: i64) -> Sight {
        db.execute_batch("BEGIN IMMEDIATE").unwrap();
        assert!(map.is_current(db, log));
        // Its beginning stays, so its own page is not written.
        let sql = "UPDATE knotrail_log SET entry=CAST(substr(entry,1,8000) AS BLOB)
            ||zeroblob(1000) WHERE number=?1";
        assert_eq!(db.execute(sql, [number]).unwrap(), 1);
        let sight = map.written(db, log).sight;
        db.execute_batch("ROLLBACK").unwrap();
        sight
    }
    #[test]
    fn a_page_that_an_entry_goes_on_with_is_known_whether_old_or_new() {
        let (dir, db, log, mut map) = desk("held");
        assert_eq!(write_over(&db, &log, &mut map, 3), Sight::Harmed);
        add(&db, 8);
        assert!(map.take_over(&db, &log, 1, &(8..9)));
        assert_eq!(write_over(&db, &log, &mut map, 3), Sight::Harmed);
        assert_eq!(write_over(&db, &log, &mut map, 8), Sight::Harmed);
        drop(db);
        fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn a_map_ends_when_not_every_page_can_have_been_seen() {
        let (dir, db, log, mut map) = desk("seen");
        db.execute_batch("BEGIN IMMEDIATE").unwrap();
        assert!(map.is_current(&db, &log));
        add(&db, 8);
        // Nobody has looked yet what stands on the page of the log.
        let written = map.written(&db, &log);
        assert_eq!(written.sight, Sight::Unread);
        assert_eq!(written.unread.len(), 1);
        // A page that a statement still uses is not in the log yet.
        let mut find = db.prepare("SELECT x FROM other").unwrap();
        db.execute("INSERT INTO other VALUES(1,1)", []).unwrap();
        let mut rows = find.query([]).unwrap();
        assert!(rows.next().unwrap().is_some());
        assert_eq!(map.written(&db, &log).sight, Sight::Unsure);
        drop(rows);
        drop(find);
        assert_ne!(map.written(&db, &log).sight, Sight::Unsure);
        db.execute_batch("COMMIT").unwrap();
        // More entries were written than the pages show.
        assert!(!map.take_over(&db, &log, 1, &(8..10)));

        let (_, _) = (fs::remove_dir_all(dir), drop(db));
        let (dir, db, log, mut map) = desk("schema");
        db.execute_batch("BEGIN IMMEDIATE").unwrap();
        assert!(map.is_current(&db, &log));
        db.execute_batch("CREATE TABLE more(x)").unwrap();
        assert_eq!(map.written(&db, &log).sight, Sight::Unsure);
        db.execute_batch("COMMIT").unwrap();
        assert!(!map.is_current(&db, &log) && !map.go_on(&db, &log));
        db.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()))
            .unwrap();
        assert!(!map.is_current(&db, &log));
        drop(db);
        fs::remove_dir_all(dir).unwrap();
    }
    /// The frames of a transaction that was taken back lie behind the log until others are
    /// written over them. A page there is not one that this transaction wrote.
    #[test]
    fn what_was_taken_back_does_not_speak_for_a_page() {
        let (dir, db, log, mut map) = desk("back");
        for number in 0..200 {
            let sql = "INSERT INTO other VALUES(?1,randomblob(900))";
            db.execute(sql, [number]).unwrap();
        }
        assert!(map.go_on(&db, &log));
        // The page that names the others is among what is taken back, and names none of them.
        db.execute_batch("BEGIN IMMEDIATE").unwrap();
        assert!(map.is_current(&db, &log));
        add(&db, 20);
        db.execute("DELETE FROM other", []).unwrap();
        db.cache_flush().unwrap();
        db.execute_batch("ROLLBACK").unwrap();
        // Two transactions later a page of the other table has a second owner.
        let root: u32 = db
            .query_row(
                "SELECT rootpage FROM sqlite_schema WHERE name='other'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        let find = "SELECT pageno FROM dbstat WHERE name='other' AND pagetype='leaf'";
        let mut find = db.prepare(find).unwrap();
        let leaves: Vec<u32> = find
            .query_map([], |r| r.get(0))
            .unwrap()
            .map(Result::unwrap)
            .collect();
        drop(find);
        db.execute_batch("BEGIN IMMEDIATE").unwrap();
        assert!(map.is_current(&db, &log));
        let frames = Frames::of(&log, 4096).unwrap().unwrap();
        let found = frames.numbers(&frames.after(&map.mark)).unwrap();
        assert!(found.contains_key(&root), "{root} {found:?}");
        // Some of them became lists of free pages in what was taken back.
        let leaf = leaves.into_iter().find(|leaf| !found.contains_key(leaf));
        let leaf = leaf.unwrap();
        let mut wrote = Wrote {
            last: 9999,
            ..Wrote::default()
        };
        for (page, frame) in &found {
            let bytes = frames.content(*frame).unwrap();
            map.take_down(&mut wrote, *page, *frame, &bytes);
        }
        let thief = db
            .query_row(
                "SELECT rootpage FROM sqlite_schema WHERE name='knotrail_session'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        let below = vec![leaf];
        let rests = vec![];
        wrote.pages.insert(thief, Names::Tree { below, rests });
        assert!(map.owners.is_strange(&wrote));
        wrote.doubtful.clear();
        assert!(!map.owners.is_strange(&wrote));
        db.execute_batch("ROLLBACK").unwrap();
        drop(db);
        fs::remove_dir_all(dir).unwrap();
    }
    /// The list of free pages begins with one that a row goes on with, or with one of a tree.
    /// SQLite writes the list there, and the page keeps its one owner.
    #[test]
    fn a_page_in_use_that_becomes_a_list_of_free_ones_is_noticed() {
        let dir = env::temp_dir().join(format!("knotrail-list-{}", process::id()));
        fs::create_dir(&dir).unwrap();
        let (mut noticed, mut lost) = (0, 0);
        for first in [0_u8, 1] {
            for turn in 0..24 {
                let path = dir.join(format!("{first}-{turn}"));
                let db = Connection::open(&path).unwrap();
                db.execute_batch(
                    "PRAGMA journal_mode=WAL; CREATE TABLE keep(k INTEGER PRIMARY KEY, x);
                     CREATE TABLE more(k INTEGER PRIMARY KEY, x);
                     WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i+1 FROM n WHERE i<60)
                     INSERT INTO more SELECT i,randomblob(3000) FROM n;",
                )
                .unwrap();
                // Read as a list, each of its pages has one free page or none.
                let mut value = vec![0_u8; 30_000];
                value.iter_mut().skip(3).step_by(4).for_each(|b| *b = first);
                db.execute("INSERT INTO keep VALUES(1,?1)", [&value])
                    .unwrap();
                db.execute("DELETE FROM more WHERE k BETWEEN 10 AND 20", [])
                    .unwrap();
                let kept = "SELECT pageno FROM dbstat WHERE name='keep'";
                let mut find = db.prepare(kept).unwrap();
                let pages: Vec<u32> = find
                    .query_map([], |r| r.get(0))
                    .unwrap()
                    .map(Result::unwrap)
                    .collect();
                drop(find);
                let log = File::open(format!("{}-wal", path.display())).unwrap();
                let Ok((mut map, _)) = Map::new(&db, &log, 999) else {
                    panic!("no map");
                };
                db.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()))
                    .unwrap();
                let mut bytes = fs::read(&path).unwrap();
                let page = pages[turn / 3 % pages.len()];
                bytes[32..36].copy_from_slice(&page.to_be_bytes());
                fs::write(&path, bytes).unwrap();
                db.release_memory().unwrap();
                db.execute_batch("BEGIN IMMEDIATE").unwrap();
                assert!(map.is_current(&db, &log));
                let sql = [
                    "DELETE FROM more WHERE k=30",
                    "INSERT INTO more VALUES(100,randomblob(3000))",
                    "DELETE FROM more WHERE k BETWEEN 30 AND 33",
                ][turn % 3];
                let is_refused = db.execute(sql, []).is_err();
                let is_strange = map.written(&db, &log).is_strange;
                if !is_refused && !is_strange {
                    db.execute_batch("COMMIT").unwrap();
                }
                let find = "SELECT x FROM keep NOT INDEXED";
                let now = db.query_row(find, [], |r| r.get::<_, Vec<u8>>(0));
                let is_lost = now.map_or(true, |now| now != value);
                noticed += u32::from(is_strange);
                lost += u32::from(is_lost && !is_refused);
                assert!(!is_lost || is_refused || is_strange, "{first} {turn}");
            }
        }
        println!("{noticed} noticed, {lost} lost if nobody had asked");
        assert!(noticed > 10 && lost > 10);
        fs::remove_dir_all(&dir).unwrap();
    }
    /// A map says nothing of a commit that it did not see, whatever hides it.
    #[test]
    fn a_commit_that_was_not_looked_at_ends_the_map() {
        let dir = env::temp_dir().join(format!("knotrail-pages-{}", process::id()));
        fs::create_dir(&dir).unwrap();
        let db = Connection::open(dir.join("db")).unwrap();
        db.execute_batch(
            "PRAGMA journal_mode=WAL; CREATE TABLE other(x); INSERT INTO other VALUES(1);
             CREATE TABLE knotrail_log(a INTEGER PRIMARY KEY, b) WITHOUT ROWID;
             CREATE TABLE knotrail_session(id INTEGER PRIMARY KEY, name);",
        )
        .unwrap();
        let log = File::open(dir.join("db-wal")).unwrap();
        let empty = || {
            let other = Connection::open(dir.join("db")).unwrap();
            let sql = "PRAGMA wal_checkpoint(TRUNCATE)";
            other.query_row(sql, [], |_| Ok(())).unwrap();
        };
        let write = || db.execute("UPDATE other SET x=x+1", []).unwrap();
        let map = || {
            // As of a transaction that was committed and looked at.
            write();
            let Ok((map, 4)) = Map::new(&db, &log, 9) else {
                panic!("no map");
            };
            map
        };
        let mut seen = map();
        assert!(seen.is_current(&db, &log));
        // Nothing was written.
        assert!(seen.go_on(&db, &log));
        write();
        assert!(!seen.is_current(&db, &log));
        assert!(seen.go_on(&db, &log) && seen.is_current(&db, &log));
        empty();
        assert!(seen.is_current(&db, &log));
        // In a log that began anew.
        write();
        assert!(!seen.is_current(&db, &log));
        assert!(seen.go_on(&db, &log) && seen.is_current(&db, &log));
        // Somebody empties it before anybody looks.
        write();
        empty();
        assert!(!seen.go_on(&db, &log));
        // And begins it anew with something that is given up.
        let mut seen = map();
        write();
        empty();
        let other = Connection::open(dir.join("db")).unwrap();
        other
            .execute_batch("BEGIN IMMEDIATE; UPDATE other SET x=0")
            .unwrap();
        other.cache_flush().unwrap();
        other.execute_batch("ROLLBACK").unwrap();
        assert!(log.metadata().unwrap().len() > 0);
        assert!(!seen.go_on(&db, &log));
        drop(other);
        let mut seen = map();
        db.execute("INSERT INTO knotrail_log VALUES(1,2)", [])
            .unwrap();
        assert!(!seen.go_on(&db, &log));
        drop(db);
        fs::remove_dir_all(&dir).unwrap();
    }
}
