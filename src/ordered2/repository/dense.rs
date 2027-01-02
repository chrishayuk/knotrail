//! Packs in the experimental form of [`dense`](crate::ordered2::dense), read from their
//! files block by block.
use super::{files::unread, segments::PART, sql, Pack, Repository};
use crate::{
    ordered2::{
        dense::{self, changed, Bytes, Dense, DEEPEST, TAIL},
        schema::Map,
        segment::Segment,
        store::Store,
        Damage, Failure,
    },
    pin, Error, Pin,
};
use rusqlite::{params, Connection, Transaction};
use sha2::{Digest, Sha256};
use std::{
    borrow::Cow,
    cell::RefCell,
    collections::{BTreeMap, VecDeque},
    fs::{self, File},
    io::{Read, Seek, SeekFrom},
};

/// The feature of a repository that has such packs. Whoever does not know it can read
/// nothing there.
pub(super) const DENSE: &str = "dense";
pub(super) const VERSION: i64 = 1;
/// Blocks whose objects stay in memory after one of them was read. A walk through a graph
/// reads two maps side by side, with one chunk of every level.
const RECENT: usize = 32;
/// How many parts of a directory are held for those who go through it in order.
const PASSING: usize = 16;

/// Refuse such a pack from now on in every program that does not know it.
pub(super) fn begin(tx: &Transaction<'_>) -> Result<(), Failure> {
    // It can be there from an earlier compaction.
    tx.execute(sql::ADD_FEATURE, params![DENSE, VERSION, "read"])?;
    is_said(tx, true)
}
/// The last of them is gone.
pub(super) fn end(tx: &Transaction<'_>) -> Result<(), Failure> {
    tx.execute(sql::DROP_FEATURE, [DENSE])?;
    is_said(tx, false)
}
/// The feature of a repository that can have packs with a table of places. Only together
/// with the one above.
pub(super) const PLACES: &str = "places";
/// Say whether there can be a pack with a table of places from now on.
pub(super) fn places(tx: &Transaction<'_>, are_there: bool) -> Result<(), Failure> {
    match are_there {
        true => tx.execute(sql::ADD_FEATURE, params![PLACES, VERSION, "read"])?,
        false => tx.execute(sql::DROP_FEATURE, [PLACES])?,
    };
    let is_said: bool = tx.query_row(sql::MUST_BE_READ, [PLACES], |r| r.get(0))?;
    (is_said == are_there)
        .then_some(())
        .ok_or(Failure::Damaged(Damage::Repository))
}
/// Refuse a dense pack of this form without the features that keep others away from it.
pub(super) fn expect_form(db: &Connection, has_places: bool) -> Result<(), Failure> {
    expect(db)?;
    if has_places && !db.query_row(sql::MUST_BE_READ, [PLACES], |r| r.get::<_, bool>(0))? {
        return Err(Failure::Damaged(Damage::Repository));
    }
    Ok(())
}
/// Whether every program that can read this repository can read such packs.
pub(super) fn is_allowed(db: &Connection) -> Result<bool, Failure> {
    Ok(db.query_row(sql::MUST_BE_READ, [DENSE], |r| r.get(0))?)
}
fn is_said(db: &Connection, expected: bool) -> Result<(), Failure> {
    (is_allowed(db)? == expected)
        .then_some(())
        .ok_or(Failure::Damaged(Damage::Repository))
}
/// Refuse such a pack without its feature. A program that does not know the feature would
/// not have been kept away from it.
pub(super) fn expect(db: &Connection) -> Result<(), Failure> {
    is_said(db, true)
}
/// How the file of a pack is written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Form {
    Usual,
    Dense {
        /// Whether it has a table of places, which only a program that knows the feature
        /// [`PLACES`] can read.
        has_places: bool,
    },
    /// Its objects can rest on those of other packs and segments.
    Changed {
        has_lists: bool,
    },
}
/// What the first bytes of a file say. The rest of it has to say the same.
pub(super) fn form(file: &mut File) -> std::io::Result<Form> {
    let mut magic = [0; dense::MAGIC.len()];
    file.seek(SeekFrom::Start(0))?;
    file.read_exact(&mut magic)?;
    Ok(match (&magic, changed::form(&magic)) {
        (dense::MAGIC, _) => Form::Dense { has_places: false },
        (dense::PLACED_MAGIC, _) => Form::Dense { has_places: true },
        (_, Some(has_lists)) => Form::Changed { has_lists },
        _ => Form::Usual,
    })
}
/// How many objects a complete one has.
pub(super) fn count(file: &mut File, length: usize) -> Result<usize, Failure> {
    let mut bytes = vec![0; length.min(TAIL)];
    file.seek(SeekFrom::Start((length - bytes.len()) as u64))?;
    file.read_exact(&mut bytes)?;
    Ok(dense::measure(&bytes, length)?[0])
}
/// Whether a pack has chunks of this map and nothing else.
pub(super) fn holds_only(pack: &Pack, map: Map) -> Result<bool, Failure> {
    let file = File::open(&pack.path).map_err(|e| unread(&e, &pack.path))?;
    DensePack::open(file, pack, PASSING)?.dense.holds_only(map)
}
/// All of it in the other form, compared with its digests.
pub(super) fn expand(bytes: &[u8], pack: &Pack) -> Result<Segment, Failure> {
    let dense = Dense::open(bytes, pack.pin)?;
    if (dense.len() as u64, bytes.len() as u64) != (pack.objects, pack.length) {
        return Err(Error::Invalid.into());
    }
    dense.expand()
}

/// Parts of the directory that were read, by number, and in the order of reading.
#[derive(Default)]
struct Windows {
    held: BTreeMap<usize, Vec<u8>>,
    order: VecDeque<usize>,
    most: usize,
    /// The digest of each, from the reading that found the whole to have its pin.
    checked: Vec<Pin>,
}
/// A file of which only the directory is kept, in part.
struct InFile {
    file: File,
    length: usize,
    /// Where the directory begins.
    start: usize,
    windows: RefCell<Windows>,
    /// Parts that are gone through in order, by number, the last ones that were read.
    passing: RefCell<VecDeque<(usize, Vec<u8>)>>,
}
impl InFile {
    fn direct(&self, at: usize, len: usize) -> Result<Vec<u8>, Failure> {
        at.checked_add(len)
            .filter(|end| *end <= self.length)
            .ok_or(Error::Invalid)?;
        let mut bytes = vec![0; len];
        let mut file = &self.file;
        file.seek(SeekFrom::Start(at as u64))?;
        file.read_exact(&mut bytes)?;
        Ok(bytes)
    }
    fn window(&self, windows: &mut Windows, i: usize) -> Result<(), Failure> {
        if windows.held.contains_key(&i) {
            return Ok(());
        }
        let at = self.start + PART * i;
        let bytes = self.direct(at, PART.min(self.length.saturating_sub(at)))?;
        if windows.checked.get(i).is_some_and(|is| pin(&bytes) != *is) {
            // Somebody may repair it, so nothing of it stays.
            windows.held.clear();
            windows.order.clear();
            return Err(Error::Damaged.into());
        }
        windows.let_go(windows.most.saturating_sub(1));
        windows.held.insert(i, bytes);
        windows.order.push_back(i);
        Ok(())
    }
}
impl Windows {
    fn let_go(&mut self, most: usize) {
        while self.held.len() > most {
            match self.order.pop_front() {
                Some(window) => self.held.remove(&window),
                None => return,
            };
        }
    }
}
impl Bytes for InFile {
    fn len(&self) -> usize {
        self.length
    }
    fn read(&self, at: usize, len: usize) -> Result<Cow<'_, [u8]>, Failure> {
        // Blocks, and the directory as a whole, are read once and not kept here.
        if at < self.start || len > PART {
            return self.direct(at, len).map(Cow::Owned);
        }
        let windows = &mut *self.windows.borrow_mut();
        let (mut from, end) = (at - self.start, at - self.start + len);
        let mut out = Vec::with_capacity(len);
        while from < end {
            self.window(windows, from / PART)?;
            let window = &windows.held[&(from / PART)];
            let to = window.len().min(from % PART + end - from);
            let part = window.get(from % PART..to).filter(|part| !part.is_empty());
            let part = part.ok_or(Error::Invalid)?;
            out.extend_from_slice(part);
            from += part.len();
        }
        Ok(Cow::Owned(out))
    }
    fn pass(&self, at: usize, len: usize) -> Result<Cow<'_, [u8]>, Failure> {
        let from = at.checked_sub(self.start).ok_or(Error::Invalid)?;
        let (window, within) = (from / PART, from % PART);
        if within + len > PART {
            return self.direct(at, len).map(Cow::Owned);
        }
        let passing = &mut *self.passing.borrow_mut();
        if !passing.iter().any(|(is, _)| *is == window) {
            let begin = self.start + PART * window;
            let bytes = self.direct(begin, PART.min(self.length.saturating_sub(begin)))?;
            passing.truncate(PASSING - 1);
            passing.push_front((window, bytes));
        }
        let held = passing.iter().find(|(is, _)| *is == window);
        let part = held.and_then(|(_, bytes)| bytes.get(within..within + len));
        Ok(Cow::Owned(part.ok_or(Error::Invalid)?.to_vec()))
    }
}

/// An object with its number and its bytes.
type Recent = (Pin, usize, Vec<u8>);
/// A block that was read, and what of it is right.
struct Block {
    number: usize,
    /// The number of the first object of the next block.
    end: usize,
    /// Its digest. To read it for each search took most of the time of a long check.
    next: Option<Pin>,
    objects: Vec<Recent>,
}
/// A pack that is read when something of it is asked for.
pub(super) struct DensePack {
    dense: Dense<InFile>,
    pin: Pin,
    /// The objects of the blocks that were read last.
    recent: VecDeque<Block>,
}
impl DensePack {
    /// Read the end of the file and compare the sizes with what the database says.
    pub fn open(mut file: File, pack: &Pack, most: usize) -> Result<Self, Failure> {
        let length = usize::try_from(pack.length).map_err(|_| Error::Limit)?;
        let mut bytes = vec![0; length.min(TAIL)];
        file.seek(SeekFrom::Start((length - bytes.len()) as u64))?;
        file.read_exact(&mut bytes)?;
        // Without a look at the whole directory, this may be damage as well as another form.
        let [objects, _, start] =
            dense::measure(&bytes, length).map_err(|_| Failure::from(Error::Damaged))?;
        if objects as u64 != pack.objects {
            return Err(Error::Damaged.into());
        }
        let windows = RefCell::new(Windows {
            most,
            ..Windows::default()
        });
        let file = InFile {
            file,
            length,
            start,
            windows,
            passing: RefCell::default(),
        };
        Ok(Self {
            dense: Dense::new(file)?,
            pin: pack.pin,
            recent: VecDeque::new(),
        })
    }
    /// How many windows its directory has.
    pub fn windows(&self) -> usize {
        (self.dense.bytes().length - self.dense.bytes().start).div_ceil(PART)
    }
    pub fn hold(&mut self, most: usize) {
        let mut windows = self.dense.bytes().windows.borrow_mut();
        windows.most = most;
        windows.let_go(most);
    }
    /// The number of an object, or None if it was not found. Damage can hide it.
    pub fn find(&self, id: &Pin) -> Result<Option<usize>, Failure> {
        if let Some((_, number, _)) = self.at_hand(id) {
            return Ok(Some(*number));
        }
        // Whoever goes through a graph asks for the next one in the file, mostly.
        for block in self.recent.iter().rev() {
            if block.next == Some(*id) {
                return Ok(Some(block.end));
            }
        }
        self.dense.find(id)
    }
    /// The object with this digest or the next greater one, and its number.
    pub fn find_from(&self, id: &Pin) -> Result<Option<(Pin, usize)>, Failure> {
        self.dense.find_from(id)
    }
    pub fn is_checked(&self) -> bool {
        !self.dense.bytes().windows.borrow().checked.is_empty()
    }
    /// Compare the whole directory with the pin, once. Nothing counts as absent before.
    /// This holds all of it in memory for a moment.
    pub fn check(&mut self) -> Result<(), Failure> {
        self.dense.check(self.pin)?;
        let (bytes, mut checked) = (self.dense.bytes(), vec![]);
        // Read again, so all of them together have to have the pin again.
        let mut whole = Sha256::new();
        for i in 0..self.windows() {
            let at = bytes.start + PART * i;
            let part = bytes.direct(at, PART.min(bytes.length - at))?;
            whole.update(&part);
            checked.push(pin(&part));
        }
        if <Pin>::from(whole.finalize()) != self.pin {
            return Err(Error::Damaged.into());
        }
        let windows = &mut *bytes.windows.borrow_mut();
        windows.held.clear();
        windows.order.clear();
        windows.checked = checked;
        Ok(())
    }
    /// An object that was read not long ago.
    fn at_hand(&self, id: &Pin) -> Option<&Recent> {
        let mut all = self.recent.iter().rev().flat_map(|block| &block.objects);
        all.find(|(is, ..)| is == id)
    }
    /// Read everything again next time. Somebody may have repaired what was damaged.
    pub fn forget(&mut self) {
        self.recent.clear();
        self.dense.bytes().windows.borrow_mut().let_go(0);
        self.dense.bytes().passing.borrow_mut().clear();
    }
    /// An object by its number, compared with its digest.
    pub fn body(&mut self, id: &Pin, number: usize) -> Result<Vec<u8>, Failure> {
        self.make(id, number, DEEPEST)
    }
    /// The same if it needs at most so many others.
    fn make(&mut self, id: &Pin, number: usize, left: u8) -> Result<Vec<u8>, Failure> {
        if let Some((.., bytes)) = self.at_hand(id) {
            return Ok(bytes.clone());
        }
        let (mut objects, mut found) = (vec![], None);
        let before = self.recent.iter().rev().find(|block| block.end == number);
        let (block, first) = match before {
            Some(before) => (before.number + 1, number),
            None => self.dense.block_of(number)?,
        };
        if let Some(bytes) = self.dense.changes(block)? {
            // Only this one is made. Its base is mostly in a block that is read already.
            let bytes = bytes.into_owned();
            let change = Dense::<InFile>::change(&bytes, number - first)?;
            let left = left.checked_sub(1).ok_or(Error::Damaged)?;
            let base = number
                .checked_sub(change.back)
                .filter(|base| *base < number);
            let base = base.ok_or(Error::Damaged)?;
            let old = self.make(&self.dense.id_at(base)?, base, left)?;
            return self.dense.apply(id, &change, &old);
        }
        let mut next = first;
        self.dense.read_block(block, |is, bytes| {
            // The others of a damaged block are as good as ever.
            if let Ok(bytes) = bytes {
                if is == *id {
                    found = Some(bytes.clone());
                }
                objects.push((is, next, bytes));
            }
            next += 1;
            Ok(())
        })?;
        let after = self.dense.id_if_any(next)?;
        if self.recent.len() == RECENT {
            self.recent.pop_front();
        }
        self.recent.push_back(Block {
            number: block,
            end: next,
            next: after,
            objects,
        });
        Ok(found.ok_or(Error::Damaged)?)
    }
}

/// A part of a pack in which something cannot be read, or a segment with changes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DamagedBlock {
    /// The name of the pack or segment.
    pub pack: Pin,
    /// The number of the block in it. A segment with changes has no blocks, so this is 0.
    pub block: usize,
    /// Every object that is lost there, also because of damage to what it rests on. All
    /// others can still be read.
    pub objects: Vec<Pin>,
}
impl Repository {
    /// As [`Self::compact`], and write the pack in the experimental dense form, which takes
    /// a fraction of the bytes for a graph of many small declarations.
    ///
    /// **From then on only a program with the feature `dense` can read this repository.**
    /// Every other refuses it by the name of that feature. [`Self::compact`] is the way back:
    /// it writes the usual form again, with the same identities. Keep a backup until this is
    /// no experiment any more.
    ///
    /// The first pack that this returns has the graphs, and each index has one of its own. An
    /// index that is left out stays so, see [`Self::drop_index`]. The last pack can have the
    /// lists of edits of the commits, so their number says nothing about the indexes.
    ///
    /// Everything has the identity that it had. Later commits are kept as what differs from
    /// older chunks, and this takes them up when it is called again.
    ///
    /// Damage to such a pack takes at least one object, and at most those of one block for
    /// each byte, see [`Self::damaged_blocks`]. Nothing here repairs it. Take a backup.
    pub fn compact_dense(
        &mut self,
        store: &Store<'_>,
        roots: &[Pin],
        limit: usize,
    ) -> Result<Vec<Pack>, Failure> {
        self.compact_as(store, roots, limit, true)
    }
    /// Read every dense pack, and name each block with an object that is lost. Then the same
    /// for every segment that has changes.
    ///
    /// If the directory or the first bytes of one are damaged, nothing says what was in it. Then this is
    /// refused as [`Error::Damaged`](crate::Error::Damaged). Packs and segments in the usual form are not read here. [`Self::load`] with [`Verify::Now`](crate::ordered2::Verify::Now) reads all.
    pub fn damaged_blocks(&self) -> Result<Vec<DamagedBlock>, Failure> {
        let mut out = vec![];
        for pack in self.packs()? {
            let bytes = fs::read(&pack.path).map_err(|e| unread(&e, &pack.path))?;
            if !dense::is_dense(&bytes) {
                // The first bytes of a dense one can be what is damaged.
                super::changes::expect_pin(&bytes, &pack.pin)?;
                continue;
            }
            let found = Dense::open(&bytes[..], pack.pin)?.damaged()?;
            out.extend(found.into_iter().map(|(block, objects)| DamagedBlock {
                pack: pack.pin,
                block,
                objects,
            }));
        }
        out.extend(self.sealed(|db| super::changes::damaged(db, &self.files))?);
        Ok(out)
    }
}
