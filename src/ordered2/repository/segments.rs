//! Finding and reading one object in the segments of a repository, without
//! reading the rest of them.
//!
//! A segment in the database is kept in parts of one size, so its middle can be
//! read without what comes before. A pack is read at a position of its file.
#[cfg(feature = "dense")]
use super::{
    changes,
    dense::{form, DensePack, Form},
};
use super::{
    files::{unread, Files},
    levels::JOINED,
    seal, sql, Pack,
};
#[cfg(feature = "dense")]
use crate::ordered2::dense::changed::{self, Name};
use crate::{
    ordered2::{
        segment::{self, Entry, ENTRY, HEADER},
        wire::Reader,
        Damage, Failure,
    },
    pin, Error, Pin,
};
use rusqlite::{Connection, ErrorCode, OptionalExtension};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, VecDeque},
    fs::File,
    io::{Read, Seek, SeekFrom},
};

/// Bytes in every part of a segment but the last. With what SQLite adds, one
/// part fills one page of 4,096 bytes.
pub(super) const PART: usize = 4032;
/// How many windows of its directory a segment keeps in memory at least, whatever the
/// limit. A directory has an entry for each object, so it grows with the history. Digests
/// are uniform: a search needs one or two windows, and no window more often than another.
/// **If a directory has many more than are kept, nearly every search reads one again.** See
/// [`Listing::share`].
const WINDOWS: usize = 32;

#[cfg(test)]
thread_local! {
    /// How many windows of directories this thread has read.
    pub(super) static READS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

enum Bytes {
    /// The first part, and the one after the last.
    Parts(i64, i64),
    Pack(File),
    /// A pack in the experimental form, which reads its own directory.
    #[cfg(feature = "dense")]
    Dense(Box<DensePack>),
}
/// Where an object lies in a segment.
#[derive(Clone, Copy, Debug)]
pub(super) struct Place {
    pub entry: Entry,
    /// 0 for the object itself. Otherwise it is there as a change, see
    /// `crate::ordered2::dense::changed`.
    pub kind: u8,
}
impl Place {
    fn whole(entry: Entry) -> Self {
        Self { entry, kind: 0 }
    }
}
/// One segment and what was read of its directory.
pub(super) struct Held {
    /// None for a pack.
    pub row: Option<Row>,
    pub pin: Pin,
    pub length: usize,
    pub objects: usize,
    bytes: Bytes,
    /// Whether its objects can be changes of others. It has a directory of its own form.
    pub is_changed: bool,
    /// Whether some of them can be lists of edits. Then its pin covers the bodies too.
    pub has_lists: bool,
    /// Windows of the directory by number.
    directory: BTreeMap<usize, Vec<u8>>,
    /// Their numbers, in the order in which they were read.
    order: VecDeque<usize>,
    /// How many of them stay.
    most: usize,
    /// The last other window.
    last: Option<(usize, Vec<u8>)>,
    is_measured: bool,
    /// The digest of each window of the directory, made in the same reading that found the
    /// whole of it to have the digest that names the segment. Empty before that.
    ///
    /// **An object counts as absent only by windows that were compared with these.**
    checked: Vec<Pin>,
}
#[derive(Clone, Copy, Debug)]
pub(super) struct Row {
    pub sequence: i64,
    pub level: i64,
    pub part: i64,
}
fn size(number: i64) -> Result<usize, Error> {
    usize::try_from(number).map_err(|_| Error::Invalid)
}
/// How many parts a segment has.
fn parts(length: usize) -> i64 {
    length.div_ceil(PART) as i64
}
impl Held {
    fn new(
        row: Option<Row>,
        pin: Pin,
        (length, objects): (i64, i64),
        bytes: Bytes,
    ) -> Result<Self, Error> {
        Ok(Self {
            row,
            pin,
            length: size(length)?,
            objects: size(objects)?,
            bytes,
            is_changed: false,
            has_lists: false,
            directory: BTreeMap::new(),
            order: VecDeque::new(),
            most: WINDOWS,
            last: None,
            is_measured: false,
            checked: vec![],
        })
    }
    /// Bytes before the entries of the directory, and of each entry.
    fn form(&self) -> (usize, usize) {
        #[cfg(feature = "dense")]
        if self.is_changed {
            return (changed::HEADER, changed::ENTRY);
        }
        (HEADER, ENTRY)
    }
    /// An entry of the directory.
    pub fn entry(&mut self, db: &Connection, i: usize) -> Result<Place, Failure> {
        let (header, entry) = self.form();
        #[cfg(feature = "dense")]
        if self.is_changed {
            // A body ends where the next one begins.
            let is_last = i + 1 >= self.objects;
            let len = if is_last { entry } else { 2 * entry };
            let bytes = self.range(db, header + entry * i, len)?;
            let (pin, offset, kind) = changed::entry(&bytes)?;
            if kind == changed::LIST && !self.has_lists {
                return Err(Error::Invalid.into());
            }
            let end = match is_last {
                true => self.length,
                false => changed::entry(&bytes[entry..])?.1,
            };
            let len = end.checked_sub(offset).ok_or(Error::Invalid)?;
            let entry = Entry { pin, offset, len };
            return Ok(Place { entry, kind });
        }
        let bytes = self.range(db, header + entry * i, entry)?;
        Ok(Place::whole(Entry::read(&mut Reader::new(&bytes))?))
    }
    /// Where the bodies begin.
    fn start(&self) -> Result<usize, Error> {
        #[cfg(feature = "dense")]
        if self.is_changed {
            let start = changed::start(self.objects, self.has_lists);
            return start.filter(|n| *n <= self.length).ok_or(Error::Invalid);
        }
        let (header, entry) = self.form();
        let start = self
            .objects
            .checked_mul(entry)
            .and_then(|n| n.checked_add(header));
        start.filter(|n| *n <= self.length).ok_or(Error::Invalid)
    }
    #[cfg(feature = "dense")]
    fn dense(&mut self) -> Option<&mut DensePack> {
        match &mut self.bytes {
            Bytes::Dense(pack) => Some(pack),
            _ => None,
        }
    }
    fn load(&self, db: &Connection, window: usize) -> Result<Vec<u8>, Failure> {
        let at = window * PART;
        let len = self.length.saturating_sub(at).min(PART);
        let found: Vec<u8> = match &self.bytes {
            Bytes::Parts(first, end) => {
                let part = Some(first + window as i64).filter(|part| part < end);
                let mut stmt = db.prepare_cached(sql::PART)?;
                let found = stmt.query_row([part], |r| r.get(0)).optional()?;
                found.ok_or(Error::Invalid)?
            }
            Bytes::Pack(file) => {
                let mut file = file;
                let mut bytes = vec![0; len];
                file.seek(SeekFrom::Start(at as u64))?;
                file.read_exact(&mut bytes)?;
                bytes
            }
            // It has no windows of this kind.
            #[cfg(feature = "dense")]
            Bytes::Dense(_) => return Err(Error::Invalid.into()),
        };
        (found.len() == len)
            .then_some(found)
            .ok_or(Error::Invalid.into())
    }
    /// How many windows its directory has.
    fn windows(&self) -> usize {
        #[cfg(feature = "dense")]
        if let Bytes::Dense(pack) = &self.bytes {
            return pack.windows();
        }
        self.objects.saturating_mul(self.form().1).div_ceil(PART)
    }
    /// Keep no more windows than this, the last ones that were read.
    fn let_go(&mut self, most: usize) {
        while self.directory.len() > most {
            match self.order.pop_front() {
                Some(window) => self.directory.remove(&window),
                None => return,
            };
        }
    }
    fn window(&mut self, db: &Connection, window: usize) -> Result<&[u8], Failure> {
        let start = self.start()?;
        if (window * PART) < start {
            if !self.directory.contains_key(&window) {
                let bytes = self.load(db, window)?;
                #[cfg(test)]
                READS.set(READS.get() + 1);
                let is_same = |is: &Pin| pin(listed(&bytes, window, start)) == *is;
                if !self.checked.get(window).is_none_or(is_same) {
                    self.forget();
                    return Err(Error::Damaged.into());
                }
                self.let_go(self.most.saturating_sub(1));
                self.directory.insert(window, bytes);
                self.order.push_back(window);
            }
            return Ok(&self.directory[&window]);
        }
        if self.last.as_ref().is_none_or(|(held, _)| *held != window) {
            self.last = Some((window, self.load(db, window)?));
        }
        Ok(self.last.as_ref().map_or(&[], |(_, bytes)| bytes))
    }
    /// Some bytes of the segment, which must have them.
    pub fn range(&mut self, db: &Connection, at: usize, len: usize) -> Result<Vec<u8>, Failure> {
        let end = at.checked_add(len).filter(|end| *end <= self.length);
        let end = end.ok_or(Error::Invalid)?;
        let (mut out, mut at) = (Vec::with_capacity(len), at);
        while at < end {
            let window = self.window(db, at / PART)?;
            let from = at % PART;
            let to = window.len().min(from + end - at);
            out.extend(&window[from..to]);
            at += to - from;
        }
        Ok(out)
    }
    /// Refuse it if its bodies are not those that its pin covers. This makes none of them.
    #[cfg(feature = "dense")]
    pub fn compare_bodies(&mut self, db: &Connection) -> Result<(), Failure> {
        let (mut all, mut at) = (Sha256::new(), self.start()?);
        let expected = self.range(
            db,
            at.checked_sub(size_of::<Pin>()).ok_or(Error::Invalid)?,
            size_of::<Pin>(),
        )?;
        while at < self.length {
            let len = (self.length - at).min(PART);
            all.update(self.range(db, at, len)?);
            at += len;
        }
        if all.finalize()[..] != expected[..] {
            self.forget();
            return Err(Error::Damaged.into());
        }
        Ok(())
    }
    /// See once that the segment begins as its row says. If not, nothing of it stays, since
    /// somebody may repair it.
    fn look(&mut self, db: &Connection) -> Result<(), Failure> {
        // Opening one did that.
        #[cfg(feature = "dense")]
        if self.dense().is_some() {
            return Ok(());
        }
        if !self.is_measured {
            let head = self.range(db, 0, self.form().0)?;
            self.begins(&head).inspect_err(|_| self.forget())?;
            self.is_measured = true;
        }
        Ok(())
    }
    /// The same, and if not, say why.
    fn measure(&mut self, db: &Connection) -> Result<(), Failure> {
        match self.look(db) {
            Err(Failure::Graph(_)) => self.judge(db),
            looked => looked,
        }
    }
    fn begins(&self, head: &[u8]) -> Result<(), Error> {
        #[cfg(feature = "dense")]
        let found = changes::measure(head, self.length)?;
        #[cfg(not(feature = "dense"))]
        let found = segment::measure(head, self.length)?;
        (found == (self.objects, self.start()?))
            .then_some(())
            .ok_or(Error::Invalid)
    }
    /// Why it does not begin as its row says. The pin covers the first bytes, so what they
    /// say of a format only counts if the directory is the one that the pin names.
    fn judge(&self, db: &Connection) -> Result<(), Failure> {
        let start = self.start()?;
        let (mut whole, mut head) = (Sha256::new(), vec![]);
        for window in 0..start.div_ceil(PART) {
            let bytes = self.load(db, window)?;
            whole.update(listed(&bytes, window, start));
            if window == 0 {
                head = bytes;
            }
        }
        if <Pin>::from(whole.finalize()) != self.pin {
            return Err(Error::Damaged.into());
        }
        Ok(self.begins(&head)?)
    }
    pub fn find(&mut self, db: &Connection, id: &Pin) -> Result<Option<Place>, Failure> {
        #[cfg(feature = "dense")]
        if let Some(pack) = self.dense() {
            // Only its block says how long it is, see [`Listing::length`].
            let entry = |number| Entry {
                pin: *id,
                offset: number,
                len: 0,
            };
            return Ok(pack.find(id)?.map(entry).map(Place::whole));
        }
        self.look(db)?;
        let mut kind = 0;
        let found = segment::search(self.objects, id, |i| {
            let place = self.entry(db, i)?;
            // The last one that is looked at is the one that is found.
            kind = place.kind;
            Ok::<_, Failure>(place.entry)
        })?;
        Ok(found.map(|(_, entry)| Place { entry, kind }))
    }
    /// An object whose digest begins like this.
    #[cfg(feature = "dense")]
    pub fn find_name(&mut self, db: &Connection, name: &Name) -> Result<Option<Place>, Failure> {
        let least = changed::least(name);
        if let Some(pack) = self.dense() {
            let found = pack
                .find_from(&least)?
                .filter(|(pin, _)| pin.starts_with(name));
            let whole = |(pin, offset)| {
                Place::whole(Entry {
                    pin,
                    offset,
                    len: 0,
                })
            };
            return Ok(found.map(whole));
        }
        self.look(db)?;
        let mut from = (0, 0);
        segment::search_from(&mut from, self.objects, &least, |i| {
            self.entry(db, i).map(|place| place.entry)
        })?;
        // The first one that is not smaller.
        if from.0 >= self.objects {
            return Ok(None);
        }
        let found = self.entry(db, from.0)?;
        Ok(found.entry.pin.starts_with(name).then_some(found))
    }
    /// Leave out those that its directory lists. They are in order, so the directory is gone
    /// through once.
    #[cfg(feature = "compute")]
    fn cross_out(&mut self, db: &Connection, ids: &mut Vec<Pin>) -> Result<(), Failure> {
        #[cfg(feature = "dense")]
        if let Some(pack) = self.dense() {
            let mut left = vec![];
            for id in ids.iter() {
                if pack.find(id)?.is_none() {
                    left.push(*id);
                }
            }
            *ids = left;
            return Ok(());
        }
        self.look(db)?;
        let (mut from, mut left) = ((0, 0), Vec::with_capacity(ids.len()));
        for id in ids.iter() {
            let found = segment::search_from(&mut from, self.objects, id, |i| {
                if self.is_changed {
                    return self.entry(db, i).map(|place| place.entry);
                }
                let at = HEADER + ENTRY * i;
                let (window, within) = (at / PART, at % PART);
                // Most entries lie in one window. Those need no copy.
                if within + ENTRY <= PART {
                    let bytes = self.window(db, window)?.get(within..within + ENTRY);
                    let bytes = bytes.ok_or(Error::Invalid)?;
                    return Ok(Entry::read(&mut Reader::new(bytes))?);
                }
                self.entry(db, i).map(|place| place.entry)
            })?;
            if found.is_none() {
                left.push(*id);
            }
        }
        *ids = left;
        Ok(())
    }
    /// Read it again next time. Somebody may have repaired what was damaged. The digests
    /// of the windows stay, since they are those of the directory that the pin names.
    pub fn forget(&mut self) {
        #[cfg(feature = "dense")]
        if let Some(pack) = self.dense() {
            pack.forget();
        }
        self.directory.clear();
        self.order.clear();
        self.last = None;
        self.is_measured = false;
    }
    /// Whether the whole directory was compared with the pin.
    fn is_checked(&self) -> bool {
        match &self.bytes {
            #[cfg(feature = "dense")]
            Bytes::Dense(pack) => pack.is_checked(),
            _ => !self.checked.is_empty(),
        }
    }
    /// An object, compared with its digest.
    pub fn body(&mut self, db: &Connection, entry: &Entry) -> Result<Vec<u8>, Failure> {
        #[cfg(feature = "dense")]
        if let Some(pack) = self.dense() {
            let body = pack.body(&entry.pin, entry.offset);
            return body.inspect_err(|_| self.forget());
        }
        // The entry can come from a damaged directory too.
        let body = self.range(db, entry.offset, entry.len);
        let body = body.inspect_err(|_| self.forget())?;
        if pin(&body) != entry.pin {
            self.forget();
            return Err(Error::Damaged.into());
        }
        Ok(body)
    }
    /// The whole directory, compared with the pin of the segment.
    pub fn entries(&mut self, db: &Connection) -> Result<Vec<Entry>, Failure> {
        let start = self.start()?;
        let mut head = Vec::with_capacity(start);
        let mut checked = Vec::with_capacity(start.div_ceil(PART));
        for window in 0..start.div_ceil(PART) {
            let part = listed(self.window(db, window)?, window, start);
            checked.push(pin(part));
            head.extend(part);
        }
        let entries = segment::entries(&head, self.length, self.pin);
        let entries = entries.inspect_err(|_| self.forget())?;
        self.checked = checked;
        Ok(entries)
    }
    /// Compare the whole directory with the pin of the segment, one window after the other,
    /// and note the digest of each. As [`Held::entries`], and nothing of it stays.
    pub fn compare(&mut self, db: &Connection) -> Result<(), Failure> {
        #[cfg(feature = "dense")]
        if let Some(pack) = self.dense() {
            return pack.check();
        }
        let (start, (header, entry)) = (self.start()?, self.form());
        self.measure(db)?;
        let mut whole = Sha256::new();
        let mut checked = Vec::with_capacity(start.div_ceil(PART));
        // Entries can begin in one window and end in the next.
        let (mut rest, mut last): (Vec<u8>, Option<Pin>) = (vec![], None);
        let mut is_sorted = true;
        for window in 0..start.div_ceil(PART) {
            let part = listed(self.window(db, window)?, window, start);
            whole.update(part);
            checked.push(pin(part));
            rest.extend(if window == 0 { &part[header..] } else { part });
            let ends = rest.len() - rest.len() % entry;
            for entry in rest[..ends].chunks_exact(entry) {
                let next = Reader::new(entry).pin()?;
                is_sorted &= last.replace(next).is_none_or(|last| last < next);
            }
            rest.drain(..ends);
        }
        if <Pin>::from(whole.finalize()) != self.pin {
            self.forget();
            return Err(Error::Damaged.into());
        }
        if !is_sorted {
            return Err(Error::Invalid.into());
        }
        self.checked = checked;
        Ok(())
    }
    /// Everything. Only its header is compared with the row.
    pub fn whole(&mut self, db: &Connection) -> Result<Vec<u8>, Failure> {
        self.measure(db)?;
        self.range(db, 0, self.length)
    }
    /// Which parts it has, from the first up to this one.
    pub fn parts(&self) -> Option<(i64, i64)> {
        match self.bytes {
            Bytes::Parts(first, end) => Some((first, end)),
            _ => None,
        }
    }
}
/// What a window has of a directory that ends here. Bodies can follow in the last one.
fn listed(bytes: &[u8], window: usize, start: usize) -> &[u8] {
    &bytes[..bytes.len().min(start - window * PART)]
}
/// What does not fit in the rows of segments or parts is damage to whoever writes.
pub(super) fn as_damage(failure: Failure) -> Failure {
    match failure {
        Failure::Graph(Error::Invalid | Error::Unsupported) => Failure::Damaged(Damage::Segments),
        Failure::Database(e) if e.sqlite_error_code() == Some(ErrorCode::DatabaseCorrupt) => {
            Failure::Damaged(Damage::Segments)
        }
        // A page of another table.
        Failure::Database(rusqlite::Error::InvalidColumnType(..)) => {
            Failure::Damaged(Damage::Segments)
        }
        other => other,
    }
}
/// A number that should be free is not: a row that a look over all of them did not show,
/// or two with one number.
pub(super) fn if_taken(e: rusqlite::Error) -> Failure {
    match e.sqlite_error_code() {
        Some(ErrorCode::ConstraintViolation) => Failure::Damaged(Damage::Segments),
        _ => e.into(),
    }
}
/// The parts that lie in the database were found to be those of the segments, each once.
/// Only [`Listing::check_parts`] says so, and nothing is removed without it.
pub(super) struct Exact(());
/// Whether the rows of a table lie in the order of their numbers.
fn in_order(db: &Connection, numbers: &str) -> Result<(), Failure> {
    let mut stmt = db.prepare(numbers)?;
    let found = stmt.query_map([], |r| r.get(0))?;
    let found = found.collect::<rusqlite::Result<Vec<i64>>>()?;
    seal::in_order(&found, Damage::Segments)
}
/// Refuse segments or parts that are out of order, which `Repository::recover` can put
/// in order. This reads the page of every part.
pub(super) fn check_order(db: &Connection) -> Result<(), Failure> {
    let mut all = [sql::SEQUENCES, sql::PART_NUMBERS].into_iter();
    all.try_for_each(|numbers| in_order(db, numbers).map_err(as_damage))
}
/// Packs as the database lists them.
pub(super) fn packs(db: &Connection, files: &Files) -> Result<Vec<Pack>, Failure> {
    let mut stmt = db.prepare_cached(sql::PACKS)?;
    let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
    let read = |row: rusqlite::Result<(Pin, i64, i64)>| {
        let (pin, length, objects) = row?;
        let sizes = [length, objects].map(u64::try_from);
        let [Ok(length), Ok(objects)] = sizes else {
            return Err(Error::Invalid.into());
        };
        Ok(Pack {
            pin,
            path: files.pack(&pin),
            length,
            objects,
        })
    };
    rows.map(read).collect()
}
/// How a segment is asked for an object.
pub(super) type Look<'l> = &'l dyn Fn(&mut Held) -> Result<Option<Place>, Failure>;
/// All segments of a repository at one moment, the newest first and the packs
/// last. Use it inside one transaction, or read it again.
#[derive(Default)]
pub(super) struct Listing(pub Vec<Held>);
impl Listing {
    /// Read the list and nothing of the segments. `before` is an older one, and
    /// what was read for it is kept. Packs that the caller has are left out.
    pub fn read(
        db: &Connection,
        files: &Files,
        before: Self,
        is_wanted: impl Fn(&Pin) -> bool,
    ) -> Result<Self, Failure> {
        let mut before: BTreeMap<_, _> =
            before.0.into_iter().map(|held| (held.pin, held)).collect();
        let mut out = Self::rows(db, &mut before)?;
        for pack in packs(db, files)?
            .into_iter()
            .filter(|pack| is_wanted(&pack.pin))
        {
            out.push(match before.remove(&pack.pin) {
                Some(held) if held.row.is_none() => held,
                _ => {
                    pack.check()?;
                    let file = File::open(&pack.path).map_err(|e| unread(&e, &pack.path))?;
                    #[cfg(feature = "dense")]
                    let mut file = file;
                    let sizes = [pack.length, pack.objects].map(i64::try_from);
                    let [Ok(length), Ok(objects)] = sizes else {
                        return Err(Error::Invalid.into());
                    };
                    #[cfg(feature = "dense")]
                    let form = form(&mut file).map_err(|e| unread(&e, &pack.path))?;
                    #[cfg(feature = "dense")]
                    let bytes = match form {
                        Form::Dense { has_places } => {
                            super::dense::expect_form(db, has_places)?;
                            Bytes::Dense(Box::new(DensePack::open(file, &pack, WINDOWS)?))
                        }
                        Form::Usual => Bytes::Pack(file),
                        Form::Changed { .. } => {
                            changes::expect(db)?;
                            Bytes::Pack(file)
                        }
                    };
                    #[cfg(not(feature = "dense"))]
                    let bytes = Bytes::Pack(file);
                    #[cfg_attr(not(feature = "dense"), allow(unused_mut))]
                    let mut held = Held::new(None, pack.pin, (length, objects), bytes)?;
                    #[cfg(feature = "dense")]
                    {
                        if let Form::Changed { has_lists } = form {
                            (held.is_changed, held.has_lists) = (true, has_lists);
                        }
                    }
                    held
                }
            });
        }
        Ok(Self(out))
    }
    /// Keep about so many bytes of all directories in memory from now on, or all that is
    /// read of them if there is no limit. A segment has its part of this by the length of its
    /// directory, and never less than [`WINDOWS`]. Without this call each keeps those.
    pub fn share(&mut self, room: Option<usize>) {
        // The numbers come from the file, so their sum can be too large.
        let lengths = self.0.iter().map(Held::windows);
        let all = lengths.fold(0, usize::saturating_add).max(1);
        for held in &mut self.0 {
            held.most = match room {
                // In floating point, since the product can be too large for a usize.
                Some(bytes) => {
                    let part = held.windows() as f64 / all as f64;
                    WINDOWS.max(((bytes / PART) as f64 * part) as usize)
                }
                None => usize::MAX,
            };
            held.let_go(held.most);
            #[cfg(feature = "dense")]
            {
                let most = held.most;
                held.dense().into_iter().for_each(|pack| pack.hold(most));
            }
        }
    }
    /// Those in the database, the newest first.
    fn rows(db: &Connection, before: &mut BTreeMap<Pin, Held>) -> Result<Vec<Held>, Failure> {
        let mut out = vec![];
        #[cfg(feature = "dense")]
        let has_changes = changes::are_there(db)?;
        let mut stmt = db.prepare_cached(sql::SEGMENTS)?;
        let mut rows = stmt.query([])?;
        while let Some(r) = rows.next()? {
            let row = Row {
                sequence: r.get(0)?,
                level: r.get(1)?,
                part: r.get(5)?,
            };
            let (pin, length): (Pin, i64) = (r.get(2)?, r.get(3)?);
            let end = row
                .part
                .checked_add(parts(size(length)?))
                .ok_or(Error::Invalid)?;
            let bytes = Bytes::Parts(row.part, end);
            let mut held = Held::new(Some(row), pin, (length, r.get(4)?), bytes)?;
            if let Some(before) = before.remove(&pin).filter(|b| b.length == held.length) {
                held.directory = before.directory;
                held.order = before.order;
                held.most = before.most;
                held.checked = before.checked;
                (held.is_changed, held.has_lists) = (before.is_changed, before.has_lists);
            } else {
                #[cfg(feature = "dense")]
                if has_changes {
                    let form = changes::form(db, row.part)?;
                    held.is_changed = form.is_some();
                    held.has_lists = form == Some(true);
                }
            }
            out.push(held);
        }
        Ok(out)
    }
    /// Those in the database, for somebody who writes. A reader takes the rows as they
    /// come. A writer gives them numbers and searches for these, so it refuses rows
    /// that are out of order.
    pub fn to_write(tx: &Connection) -> Result<Self, Failure> {
        let listing = Self(Self::rows(tx, &mut BTreeMap::new()).map_err(as_damage)?);
        let rows = listing.0.iter().rev().filter_map(|held| held.row);
        let numbers: Vec<i64> = rows.map(|row| row.sequence).collect();
        seal::in_order(&numbers, Damage::Segments)?;
        Ok(listing)
    }
    /// Ask this before a commit is added. A search has to find the beginning of every
    /// segment, or what is written now would rest on something that nobody can read.
    /// Levels keep them few. The other parts are read only if so many new segments make
    /// a join due.
    pub fn check(tx: &Connection, new: usize) -> Result<Option<Exact>, Failure> {
        let mut listing = Self::to_write(tx)?;
        let mut all = listing.0.iter_mut();
        all.try_for_each(|held| match held.measure(tx) {
            Err(Failure::Graph(Error::Damaged)) => Err(Failure::Damaged(Damage::Segments)),
            measured => measured.map_err(as_damage),
        })?;
        let is_due = listing.level(0).count() + new >= JOINED;
        is_due.then(|| listing.check_parts(tx)).transpose()
    }
    /// Ask this before anything is removed: the parts that lie there are those of these
    /// segments, one after the other, and no more. This reads the page of every part. If a
    /// page is there twice, a part that is removed at one place is gone at the other too,
    /// whatever is named there.
    pub fn check_parts(&self, db: &Connection) -> Result<Exact, Failure> {
        let mut ranges: Vec<_> = self.0.iter().filter_map(Held::parts).collect();
        ranges.sort_unstable();
        let is_apart = ranges.windows(2).all(|two| two[0].1 <= two[1].0);
        let mut expected = ranges.into_iter().flat_map(|(first, end)| first..end);
        let mut stmt = db.prepare_cached(sql::PART_NUMBERS)?;
        let mut rows = stmt.query([])?;
        let mut is_exact = is_apart;
        while let Some(row) = rows.next().map_err(|e| as_damage(e.into()))? {
            is_exact &= expected.next() == Some(row.get(0)?);
        }
        match is_exact && expected.next().is_none() {
            true => Ok(Exact(())),
            false => Err(Failure::Damaged(Damage::Segments)),
        }
    }
    /// Names all segments and where they are, oldest first. The pin of each covers its
    /// objects.
    pub fn digest(&self) -> Pin {
        let mut all = seal::Row::of("knotrail_segment");
        for held in self.0.iter().rev() {
            if let Some(row) = held.row {
                let one = all.number(row.sequence).number(row.level).blob(&held.pin);
                let sizes = [held.length as i64, held.objects as i64, row.part];
                all = sizes.into_iter().fold(one, seal::Row::number);
            }
        }
        all.digest()
    }
    /// The segments of one level, the newest first.
    pub fn level(&self, level: i64) -> impl Iterator<Item = &Held> {
        let is_member = move |held: &&Held| held.row.is_some_and(|row| row.level == level);
        self.0.iter().filter(is_member)
    }
    /// Ask this before everything is dropped. What the segments say does not matter
    /// then, and whoever still has all of it can repair them that way.
    pub fn check_found(tx: &Connection) -> Result<(), Failure> {
        let listing = Self::to_write(tx)?;
        let begin = |held: &Held| held.load(tx, 0).map(drop).map_err(as_damage);
        listing.0.iter().try_for_each(begin)?;
        listing.check_parts(tx).map(drop)
    }
    /// The numbers for a new segment and its first part, above all that are there.
    pub fn next(&self, tx: &Connection) -> Result<(i64, i64), Failure> {
        let newest = self.0.first().and_then(|held| held.row);
        let newest = newest.map_or(0, |row| row.sequence);
        let last: i64 = tx.query_row(sql::LAST_PART, [], |r| r.get(0))?;
        let named = self.0.iter().filter_map(Held::parts);
        let end = named.map(|(_, end)| end).max().unwrap_or(0);
        match (newest.checked_add(1), last.checked_add(1)) {
            // A part that belongs to nobody is a row of something else.
            (Some(sequence), Some(part)) if part == end.max(1) => Ok((sequence, part)),
            _ => Err(Failure::Damaged(Damage::Segments)),
        }
    }
    /// Which segment has an object, and where. None says only that it was not found, as a
    /// damaged directory can hide it. That is enough to write it once more.
    ///
    /// A segment that is damaged says nothing of the others, so they are searched too. Only
    /// if none of them has it, this is refused because of the damage.
    pub fn find(&mut self, db: &Connection, id: &Pin) -> Result<Option<(usize, Place)>, Failure> {
        self.search(db, &|held| held.find(db, id))
    }
    fn search(
        &mut self,
        db: &Connection,
        look: Look<'_>,
    ) -> Result<Option<(usize, Place)>, Failure> {
        let mut damaged = None;
        for (i, held) in self.0.iter_mut().enumerate() {
            match look(held) {
                Ok(Some(place)) => return Ok(Some((i, place))),
                Ok(None) => {}
                Err(Failure::Graph(_)) => damaged = damaged.or(Some(i)),
                Err(unread) => return Err(unread),
            }
        }
        let Some(i) = damaged else {
            return Ok(None);
        };
        self.0[i].measure(db)?;
        Ok(look(&mut self.0[i])?.map(|place| (i, place)))
    }
    /// Whether the directories list all of these, which are in order and each once. False
    /// says nothing, since a damaged directory can hide an object.
    #[cfg(feature = "compute")]
    pub fn lists(&mut self, db: &Connection, ids: &[Pin]) -> Result<bool, Failure> {
        let mut left = ids.to_vec();
        for held in &mut self.0 {
            if left.is_empty() {
                break;
            }
            match held.cross_out(db, &mut left) {
                Ok(()) | Err(Failure::Graph(_)) => {}
                Err(unread) => return Err(unread),
            }
        }
        Ok(left.is_empty())
    }
    /// As [`Listing::find`], and None only if no segment has it.
    ///
    /// Damage in a directory can hide an object. So before one counts as missing, the
    /// directory of every segment and pack is compared with its pin, once. **Then this
    /// searches again,** since a window that was damaged in the first search can have been
    /// let go, and read anew and whole for the comparison. The bodies are not read for it.
    pub fn find_surely(
        &mut self,
        db: &Connection,
        id: &Pin,
    ) -> Result<Option<(usize, Place)>, Failure> {
        self.search_surely(db, &|held| held.find(db, id))
    }
    pub(super) fn search_surely(
        &mut self,
        db: &Connection,
        look: Look<'_>,
    ) -> Result<Option<(usize, Place)>, Failure> {
        loop {
            if let Some(found) = self.search(db, look)? {
                return Ok(Some(found));
            }
            let is_new = |held: &&mut Held| !held.is_checked();
            let mut are_checked = true;
            for held in self.0.iter_mut().filter(is_new) {
                held.compare(db)?;
                are_checked = false;
            }
            if are_checked {
                return Ok(None);
            }
        }
    }
    /// An object, or None if no segment has it.
    pub fn read_object(&mut self, db: &Connection, id: &Pin) -> Result<Option<Vec<u8>>, Failure> {
        let found = self.find_surely(db, id)?;
        found.map(|found| self.body(db, found)).transpose()
    }
    /// An object that was found, compared with its digest.
    pub fn body(
        &mut self,
        db: &Connection,
        (i, place): (usize, Place),
    ) -> Result<Vec<u8>, Failure> {
        #[cfg(feature = "dense")]
        if self.0[i].is_changed {
            return self.make(db, (i, place));
        }
        self.0[i].body(db, &place.entry)
    }
    /// How long it is.
    pub fn length(
        &mut self,
        db: &Connection,
        (i, place): (usize, Place),
    ) -> Result<usize, Failure> {
        // Only its block, or its base, says how long it is.
        #[cfg(feature = "dense")]
        if self.0[i].is_changed || matches!(self.0[i].bytes, Bytes::Dense(_)) {
            return Ok(self.body(db, (i, place))?.len());
        }
        let _ = (db, i);
        Ok(place.entry.len)
    }
    /// One that something else names.
    pub fn get(&mut self, db: &Connection, id: &Pin) -> Result<Vec<u8>, Failure> {
        let found = self.read_object(db, id)?;
        found.ok_or(Error::Incomplete.into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ordered2::Segment;
    use rusqlite::params;
    use std::mem;

    /// Entries that begin in one window.
    const EACH: usize = PART / ENTRY;
    /// More windows than are kept.
    const MANY: usize = EACH * (WINDOWS + 18);
    /// The window that gets damaged.
    const EARLY: i64 = 5;

    fn id(n: usize) -> Pin {
        pin(&n.to_le_bytes())
    }
    fn body(n: usize) -> Vec<u8> {
        n.to_le_bytes().to_vec()
    }
    fn segment(numbers: impl Iterator<Item = usize>) -> Segment {
        Segment::seal(numbers.map(|n| (id(n), body(n))).collect())
    }
    struct File {
        db: Connection,
        listing: Listing,
    }
    impl File {
        fn new(segment: &Segment) -> Self {
            let db = Connection::open_in_memory().unwrap();
            db.execute_batch(
                "CREATE TABLE knotrail_segment(sequence INTEGER PRIMARY KEY, level INTEGER,
                   pin BLOB, length INTEGER, objects INTEGER, part INTEGER);
                 CREATE TABLE knotrail_part(part INTEGER PRIMARY KEY, data BLOB);
                 CREATE TABLE knotrail_feature(name TEXT PRIMARY KEY, version INTEGER, need TEXT);",
            )
            .unwrap();
            let listing = Listing::default();
            let mut file = Self { db, listing };
            file.put(segment, 1);
            file
        }
        /// Have only this segment, with its first part here, as another writer leaves it.
        fn put(&mut self, segment: &Segment, first: i64) {
            let drop = "DELETE FROM knotrail_segment; DELETE FROM knotrail_part;";
            self.db.execute_batch(drop).unwrap();
            for (part, data) in (first..).zip(segment.bytes().chunks(PART)) {
                self.db.execute(sql::ADD_PART, params![part, data]).unwrap();
            }
            let (objects, _) = segment::measure(segment.bytes(), segment.bytes().len()).unwrap();
            let sizes = [segment.bytes().len(), objects].map(|n| n as i64);
            let add = "INSERT INTO knotrail_segment VALUES(1,0,?1,?2,?3,?4)";
            let row = params![segment.pin(), sizes[0], sizes[1], first];
            self.db.execute(add, row).unwrap();
            let before = mem::take(&mut self.listing).0.into_iter();
            let mut before = before.map(|held| (held.pin, held)).collect();
            self.listing = Listing(Listing::rows(&self.db, &mut before).unwrap());
        }
        fn run(&self, sql: &str) {
            self.db.execute_batch(sql).unwrap();
        }
        fn read(&mut self, n: usize) -> Result<Option<Vec<u8>>, Failure> {
            self.listing.read_object(&self.db, &id(n))
        }
    }
    /// The numbers of the objects whose entries lie in this window alone.
    fn inside(segment: &Segment, window: usize) -> Vec<usize> {
        let place = |n: &usize| {
            let found = segment.bytes()[HEADER..].chunks(ENTRY);
            let at = found.take(MANY).position(|entry| entry[..32] == id(*n));
            HEADER + ENTRY * at.unwrap()
        };
        let is_inside = |n: &usize| {
            let at = place(n);
            at / PART == window && (at + ENTRY - 1) / PART == window
        };
        (0..MANY).filter(is_inside).collect()
    }
    /// Going through the directories once finds what a search for each finds, over several
    /// segments that share objects, and damage never makes it say that something is there.
    #[cfg(feature = "compute")]
    #[test]
    fn a_walk_through_the_directories_finds_what_searches_find() {
        let sorted = |numbers: &mut dyn Iterator<Item = usize>| {
            let mut ids: Vec<Pin> = numbers.map(id).collect();
            ids.sort_unstable();
            ids
        };
        let ids_of = |step| sorted(&mut (0..MANY).step_by(step));
        let parts = [(0..MANY, 3), (1..MANY, 5), (EACH..2 * MANY, 7)];
        let mut files = parts.map(|(all, step)| File::new(&segment(all.step_by(step))));
        // Of each segment one here, on the connection of its own file.
        let is_there = |n: &usize| [(0, 3), (1, 5)].iter().any(|(at, by)| n % by == *at);
        let (first, rest) = files.split_first_mut().unwrap();
        for step in [1, 2, 11, 97] {
            let mut left = sorted(&mut (0..MANY).step_by(step));
            first.listing.0[0].cross_out(&first.db, &mut left).unwrap();
            let second = &mut rest[0];
            second.listing.0[0]
                .cross_out(&second.db, &mut left)
                .unwrap();
            let absent = |n: &usize| !is_there(n);
            assert_eq!(left, sorted(&mut (0..MANY).step_by(step).filter(absent)));
        }
        let mut lists = |numbers: &mut dyn Iterator<Item = usize>| {
            let ids = sorted(numbers);
            first.listing.lists(&first.db, &ids).unwrap()
        };
        assert!(lists(&mut (0..MANY).step_by(3)) && lists(&mut (0..0)));
        for n in (1..MANY).step_by(301).filter(|n| n % 3 > 0) {
            assert!(!lists(&mut (0..MANY).step_by(3).chain([n])), "{n}");
        }
        // The directory ends too early or has a hole. To read it gives an error of the graph.
        for harm in [
            "UPDATE knotrail_part SET data=substr(data,1,4000) WHERE part=6",
            "DELETE FROM knotrail_part WHERE part=6",
        ] {
            let mut file = File::new(&segment((0..MANY).step_by(3)));
            file.run(harm);
            let mut left = ids_of(3);
            let read = file.listing.0[0].cross_out(&file.db, &mut left);
            assert!(matches!(read, Err(Failure::Graph(_))), "{harm}: {read:?}");
            file.listing.0[0].forget();
            assert!(!file.listing.lists(&file.db, &ids_of(3)).unwrap(), "{harm}");
        }
        // Something is hidden, or the whole segment is.
        first.listing.0[0].forget();
        first.run("UPDATE knotrail_part SET data=zeroblob(length(data)) WHERE part=6");
        let ids = sorted(&mut (0..MANY).step_by(3));
        assert!(!first.listing.lists(&first.db, &ids).unwrap());
        first.listing.0[0].forget();
        first.run("DROP TABLE knotrail_part");
        assert!(first.listing.lists(&first.db, &ids).is_err());
    }
    #[test]
    fn a_long_directory_is_not_kept_and_answers_the_same() {
        let mut file = File::new(&segment(0..MANY));
        for round in 0..2 {
            for n in 0..MANY {
                assert_eq!(file.read(n).unwrap(), Some(body(n)), "{round}");
                assert!(file.listing.0[0].directory.len() <= WINDOWS);
            }
            assert_eq!(file.read(MANY + round).unwrap(), None);
            assert!(!file.listing.0[0].checked.is_empty());
        }
    }
    /// **Without a limit each window is read once, however long the directory is.** With one
    /// it is read again and again, but no more stay than there is room for.
    #[test]
    fn a_directory_is_read_once_if_there_is_no_limit() {
        let windows = (HEADER + ENTRY * MANY).div_ceil(PART);
        let room = |windows: usize| Some(windows * PART);
        let cases = [
            (None, windows),
            (room(windows), windows),
            (room(WINDOWS + 5), WINDOWS + 5),
            (room(0), WINDOWS),
        ];
        for (room, most) in cases {
            let mut file = File::new(&segment(0..MANY));
            file.listing.share(room);
            READS.set(0);
            for n in (0..MANY).chain(0..MANY) {
                assert_eq!(file.read(n).unwrap(), Some(body(n)));
            }
            let held = &file.listing.0[0];
            assert_eq!(held.directory.len(), most, "{room:?}");
            assert_eq!(held.order.len(), most);
            match most == windows {
                true => assert_eq!(READS.get(), windows, "{room:?}"),
                false => assert!(READS.get() > 10 * windows, "{room:?}"),
            }
            // A limit that comes later counts for what is there.
            file.listing.share(Some(0));
            assert_eq!(file.listing.0[0].directory.len(), WINDOWS);
            assert_eq!(file.read(1).unwrap(), Some(body(1)));
        }
    }
    /// A long directory gets more of the room than a short one, and all of it is one number.
    #[test]
    fn segments_share_the_room_by_the_length_of_their_directories() {
        let held = |objects| {
            let bytes = Bytes::Parts(0, 0);
            Held::new(None, id(0), (i64::MAX, objects), bytes).unwrap()
        };
        let each = EACH as i64;
        let mut listing = Listing(vec![held(each), held(1_000 * each), held(3_000 * each)]);
        listing.share(Some(400 * PART));
        let most: Vec<_> = listing.0.iter().map(|held| held.most).collect();
        assert_eq!(most, [WINDOWS, 99, 299]);
        // Numbers of a damaged file.
        let mut listing = Listing(vec![held(i64::MAX), held(i64::MAX)]);
        listing.share(Some(usize::MAX));
        listing.share(None);
        assert!(listing.0.iter().all(|held| held.most == usize::MAX));
    }
    /// Whether the directory was compared before or not, an object that is there is never
    /// said to be absent because a window is not what it was.
    #[test]
    fn a_window_that_is_not_what_it_was_hides_nothing() {
        let whole = segment(0..MANY);
        let of_window = inside(&whole, EARLY as usize);
        let first = EARLY + 1;
        let faults = [
            // Exchanged with another one of the segment.
            format!(
                "CREATE TEMP TABLE two AS SELECT * FROM knotrail_part WHERE part IN ({first},9);
                 UPDATE knotrail_part SET data=(SELECT data FROM two WHERE two.part<>knotrail_part.part)
                 WHERE part IN ({first},9);"
            ),
            // What the window was in another directory, whole in itself.
            format!("UPDATE knotrail_part SET data=older FROM (SELECT data AS older FROM other)
                     WHERE part={first};"),
            // Of all entries only the first bytes are others.
            format!("UPDATE knotrail_part SET data=CAST(zeroblob(1) || substr(data,2) AS BLOB)
                     WHERE part={first};"),
            format!("UPDATE knotrail_part SET data=substr(data,1,4000) WHERE part={first};"),
            format!("DELETE FROM knotrail_part WHERE part={first};"),
            "ALTER TABLE knotrail_part RENAME TO gone;".to_string(),
        ];
        let older = segment(MANY..2 * MANY);
        for (at, fault) in faults.iter().enumerate() {
            for is_checked in [false, true] {
                let mut file = File::new(&whole);
                if is_checked {
                    assert_eq!(file.read(MANY).unwrap(), None);
                    file.listing.0[0].directory.clear();
                }
                let from = EARLY as usize * PART;
                let other = &older.bytes()[from..from + PART];
                file.run("CREATE TABLE other(data BLOB)");
                file.db
                    .execute("INSERT INTO other VALUES(?1)", [other])
                    .unwrap();
                file.run(fault);
                let mut refused = 0;
                for n in &of_window {
                    match file.read(*n) {
                        Ok(found) => assert_eq!(found, Some(body(*n)), "{at} {is_checked}"),
                        Err(_) => refused += 1,
                    }
                }
                // Without a comparison, what is found by the other entries is right.
                assert!(refused > 0 || !is_checked, "{at}");
            }
        }
    }
    /// One bit of a digest is another one, and the order of the entries is as before. Only
    /// the pin of the whole directory shows that.
    #[test]
    fn a_directory_that_is_not_what_its_pin_says_is_refused() {
        let whole = segment(0..MANY);
        for window in [EARLY as usize, WINDOWS + 10] {
            let n = inside(&whole, window)[EACH / 2];
            let from = window * PART;
            let mut data = whole.bytes()[from..from + PART].to_vec();
            let at = data.windows(32).position(|bytes| bytes == id(n)).unwrap();
            data[at + 31] ^= 1;
            let mut file = File::new(&whole);
            let harm = "UPDATE knotrail_part SET data=?2 WHERE part=?1";
            let harm = file.db.execute(harm, params![window as i64 + 1, data]);
            assert_eq!(harm.unwrap(), 1);
            for n in [n, MANY] {
                let refused = file.read(n).unwrap_err();
                assert!(
                    matches!(refused, Failure::Graph(Error::Damaged)),
                    "{refused:?}"
                );
                assert!(file.listing.0[0].checked.is_empty());
            }
        }
    }
    /// The search misses in a damaged window. That one is let go while the whole directory
    /// is read, and by then somebody has repaired it.
    #[test]
    fn what_a_damaged_window_hid_is_found_once_it_is_whole() {
        let whole = segment(0..MANY);
        let last = WINDOWS + 10;
        let n = inside(&whole, last)[EACH / 2];
        let mut file = File::new(&whole);
        let part = last as i64 + 1;
        file.run(&format!(
            "UPDATE knotrail_part SET data=zeroblob({PART}) WHERE part={part}"
        ));
        assert!(file.listing.find(&file.db, &id(n)).unwrap().is_none());
        let data = &whole.bytes()[last * PART..][..PART];
        let repair = "UPDATE knotrail_part SET data=?2 WHERE part=?1";
        file.db.execute(repair, params![part, data]).unwrap();
        assert_eq!(file.read(n).unwrap(), Some(body(n)));
    }
    /// The first window tells the format, and it is damaged for a while. That is no other
    /// format, and nothing of it is kept.
    #[test]
    fn a_damaged_beginning_is_no_other_format_and_is_read_again() {
        for count in [3, MANY] {
            let whole = segment(0..count);
            let data = &whole.bytes()[..whole.bytes().len().min(PART)];
            for harmed in [0..data.len(), 0..1, 7..8, 8..9, 16..17, 24..25] {
                let mut file = File::new(&whole);
                let mut harm = data.to_vec();
                harm[harmed.clone()].iter_mut().for_each(|byte| *byte ^= 4);
                let set = "UPDATE knotrail_part SET data=?1 WHERE part=1";
                file.db.execute(set, [harm]).unwrap();
                for n in [1, count] {
                    let refused = file.read(n).unwrap_err();
                    let is_damage = matches!(refused, Failure::Graph(Error::Damaged));
                    assert!(is_damage, "{harmed:?}: {refused:?}");
                }
                let refused = Listing::check(&file.db, 1).map(drop).unwrap_err();
                let is_damage = matches!(refused, Failure::Damaged(Damage::Segments));
                assert!(is_damage, "{harmed:?}: {refused:?}");
                file.db.execute(set, [data]).unwrap();
                assert_eq!(file.read(1).unwrap(), Some(body(1)), "{harmed:?}");
                assert_eq!(file.read(count).unwrap(), None);
            }
        }
    }
    /// The entry of an object leads out of the segment. It is read again too.
    #[test]
    fn an_entry_that_leads_nowhere_is_read_again() {
        let whole = segment(0..3);
        let mut file = File::new(&whole);
        let mut harm = whole.bytes().to_vec();
        for entry in harm[HEADER..HEADER + 3 * ENTRY].chunks_mut(ENTRY) {
            entry[38] = 1;
        }
        let set = "UPDATE knotrail_part SET data=?1 WHERE part=1";
        file.db.execute(set, [harm]).unwrap();
        file.read(1).unwrap_err();
        file.db.execute(set, [whole.bytes()]).unwrap();
        assert_eq!(file.read(1).unwrap(), Some(body(1)));
    }
    /// A directory that the pin names, and that says another format, is whole.
    #[test]
    fn another_format_is_told_from_damage_by_the_pin() {
        let mut bytes = segment(0..3).bytes().to_vec();
        bytes[7] += 1;
        let own = pin(&bytes[..HEADER + 3 * ENTRY]);
        let mut file = File::new(&segment(0..3));
        let set = "UPDATE knotrail_part SET data=?1 WHERE part=1";
        file.db.execute(set, [&bytes]).unwrap();
        for (named, expected) in [(own, Error::Unsupported), (id(1), Error::Damaged)] {
            file.listing.0[0].pin = named;
            let refused = file.read(1).unwrap_err();
            assert!(matches!(refused, Failure::Graph(e) if e == expected));
            // The same for a file that is read whole or in place.
            let mut store = crate::ordered2::Store::new();
            let verify = crate::ordered2::Verify::Now;
            let refused = store.attach(bytes.clone(), named, verify);
            assert_eq!(refused.unwrap_err(), expected);
            let mounted = segment::Mounted::open(Box::new(bytes.clone()), Some(named));
            assert_eq!(mounted.err(), Some(expected));
        }
    }
    #[test]
    fn another_directory_takes_nothing_over_from_the_one_before() {
        let (one, two) = (segment(0..MANY), segment(MANY / 2..2 * MANY));
        let mut file = File::new(&one);
        assert_eq!(file.read(2 * MANY).unwrap(), None);
        // The same one at another place keeps what is known of it.
        file.put(&one, 1000);
        assert!(!file.listing.0[0].checked.is_empty());
        assert_eq!(file.read(1).unwrap(), Some(body(1)));
        file.put(&two, 1);
        let held = &file.listing.0[0];
        assert!(held.checked.is_empty() && held.directory.is_empty());
        for n in [MANY, 2 * MANY - 1] {
            assert_eq!(file.read(n).unwrap(), Some(body(n)));
        }
        assert_eq!(file.read(1).unwrap(), None);
    }
}
