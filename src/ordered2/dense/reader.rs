//! Reading objects out of a segment, one block at a time.
use super::{
    block,
    column::Places,
    table::{self, Table},
    ENTRY, FOOT, MAGIC, NUMBER, PLACE, PLACED_FOOT, PLACED_MAGIC,
};
#[cfg(feature = "dense")]
use super::{block::Later, changed::DEEPEST, delta};
#[cfg(feature = "dense")]
use crate::ordered2::schema::Map;
use crate::{
    ordered2::{
        segment::{self, Segment},
        wire::{Reader, PIN},
        Failure,
    },
    pin, Error, Pin,
};
use std::{
    borrow::Cow,
    cell::Cell,
    num::NonZero,
    sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed},
        Mutex, OnceLock, PoisonError,
    },
    thread,
};

/// Where the bytes of a segment are: in memory, mapped, or in a file that is read in parts.
pub(crate) trait Bytes {
    fn len(&self) -> usize;
    /// Some of them. An error if they are not there or cannot be read.
    fn read(&self, at: usize, len: usize) -> Result<Cow<'_, [u8]>, Failure>;
    /// The same for a part of the directory that is gone through in order, so that nobody
    /// needs to keep it. What it says has to be compared with something else.
    fn pass(&self, at: usize, len: usize) -> Result<Cow<'_, [u8]>, Failure> {
        self.read(at, len)
    }
}
impl Bytes for &[u8] {
    fn len(&self) -> usize {
        <[u8]>::len(self)
    }
    fn read(&self, at: usize, len: usize) -> Result<Cow<'_, [u8]>, Failure> {
        let end = at.checked_add(len).ok_or(Error::Invalid)?;
        Ok(Cow::Borrowed(self.get(at..end).ok_or(Error::Invalid)?))
    }
}
/// So many bytes at the end of a pack say what [`shape`] needs, or all of it if it is shorter.
pub(crate) const TAIL: usize = PLACED_FOOT;
/// Numbers of objects and blocks and the beginning of the directory, from the last bytes of
/// a segment of this length, at least those of its foot.
pub(crate) fn measure(tail: &[u8], length: usize) -> Result<[usize; 3], Error> {
    shape(tail, length).map(|shape| [shape.objects, shape.blocks, shape.start])
}
/// What the foot of a pack says.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Shape {
    pub objects: usize,
    pub blocks: usize,
    /// Where the directory begins.
    pub start: usize,
    /// Where the table of places begins, and how many places it has, if there is one.
    pub places: Option<(usize, usize)>,
}
impl Shape {
    fn magic(&self) -> &'static [u8; 8] {
        match self.places {
            Some(_) => PLACED_MAGIC,
            None => MAGIC,
        }
    }
    fn foot(&self) -> usize {
        match self.places {
            Some(_) => PLACED_FOOT,
            None => FOOT,
        }
    }
}
/// The same, from the last bytes of a pack, which end with the magic of its form.
pub(crate) fn shape(tail: &[u8], length: usize) -> Result<Shape, Error> {
    let is_placed = tail.ends_with(PLACED_MAGIC);
    let foot = if is_placed { PLACED_FOOT } else { FOOT };
    let at = tail.len().checked_sub(foot).ok_or(Error::Invalid)?;
    let mut r = Reader::new(&tail[at..]);
    let (objects, blocks, start) = (r.size()?, r.size()?, r.size()?);
    let places = match is_placed {
        true => Some((r.size()?, r.size()?)),
        false => None,
    };
    let end = r.size()?;
    let size = objects.checked_mul(ENTRY);
    let size = size.and_then(|n| n.checked_add(blocks.checked_mul(PLACE)?));
    let table = size.and_then(|n| n.checked_add(start));
    let is_right = match places {
        None => r.rest() == MAGIC && table.and_then(|n| n.checked_add(FOOT)) == Some(end),
        Some((count, at)) => {
            let heads = count.div_ceil(table::SECTION).checked_mul(table::HEAD);
            let most = end.checked_sub(PLACED_FOOT);
            let fits = heads.zip(most).is_some_and(|(heads, most)| {
                at.checked_add(heads)
                    .is_some_and(|table_end| table_end <= most)
            });
            r.rest() == PLACED_MAGIC && count > 0 && table == Some(at) && fits
        }
    };
    (is_right && start >= MAGIC.len() && end == length)
        .then_some(Shape {
            objects,
            blocks,
            start,
            places: places.map(|(count, at)| (at, count)),
        })
        .ok_or(Error::Invalid)
}
fn word(bytes: &[u8]) -> Result<usize, Error> {
    Reader::new(bytes).size()
}

/// A segment. Its objects are made again when they are asked for, and each is compared with
/// its digest.
pub(crate) struct Dense<B> {
    bytes: B,
    objects: usize,
    blocks: usize,
    /// Where the directory begins.
    start: usize,
    /// Where the table of places begins and how many it has, if there is one.
    places: Option<(usize, usize)>,
    /// The table, from the first time it was needed.
    table: OnceLock<Table>,
}
/// What became of an object of a block.
pub(crate) type Read = Result<Vec<u8>, Error>;

impl<B: Bytes> Dense<B> {
    /// Read how large it is, and nothing else. **The directory was not compared with
    /// anything then,** so an object can be hidden until [`Dense::check`] was asked. What is
    /// read is right all the same.
    pub fn new(bytes: B) -> Result<Self, Failure> {
        let tail = bytes.len().min(TAIL);
        let tail = bytes.read(bytes.len() - tail, tail)?;
        let shape = shape(&tail, bytes.len())?;
        drop(tail);
        Ok(Self {
            bytes,
            objects: shape.objects,
            blocks: shape.blocks,
            start: shape.start,
            places: shape.places,
            table: OnceLock::new(),
        })
    }
    fn shape(&self) -> Shape {
        Shape {
            objects: self.objects,
            blocks: self.blocks,
            start: self.start,
            places: self.places,
        }
    }
    /// The table of places, if there is one. **Only the pin of the pack says that it is
    /// right,** and a wrong one gives objects with other digests.
    fn places(&self) -> Result<Option<&Table>, Failure> {
        let Some((at, count)) = self.places else {
            return Ok(None);
        };
        if let Some(table) = self.table.get() {
            return Ok(Some(table));
        }
        let len = self.bytes.len() - PLACED_FOOT - at;
        let bytes = self.bytes.read(at, len)?.into_owned();
        let table = Table::read(bytes, count).map_err(|_| Error::Damaged)?;
        Ok(Some(self.table.get_or_init(|| table)))
    }
    /// The same with the directory compared with the pin of the segment.
    pub fn open(bytes: B, expected: Pin) -> Result<Self, Failure> {
        let damaged = |failure| match failure {
            // Without the directory that has the pin, nothing tells another format from damage.
            Failure::Graph(_) => Error::Damaged.into(),
            unread => unread,
        };
        let dense = Self::new(bytes).map_err(damaged)?;
        dense.check(expected)?;
        Ok(dense)
    }
    pub fn len(&self) -> usize {
        self.objects
    }
    #[cfg(feature = "dense")]
    pub fn bytes(&self) -> &B {
        &self.bytes
    }
    /// Compare the directory with the pin of the segment, and see that a search in it finds
    /// everything. This holds the whole directory in memory, if it is not there already.
    pub fn check(&self, expected: Pin) -> Result<(), Failure> {
        let all = self.bytes.read(self.start, self.bytes.len() - self.start)?;
        let is_ours = *self.bytes.read(0, MAGIC.len())? == *self.shape().magic();
        if !is_ours || pin(&all) != expected {
            return Err(Error::Damaged.into());
        }
        if let Some((at, count)) = self.places {
            let table = &all[at - self.start..all.len() - self.shape().foot()];
            let table = Table::read(table.to_vec(), count)?;
            // One that was read before this has to be the one that has the pin.
            if let Err(table) = self.table.set(table) {
                if self.table.get() != Some(&table) {
                    return Err(Error::Damaged.into());
                }
            }
        }
        let (pins, rest) = all.split_at(PIN * self.objects);
        let (order, rest) = rest.split_at(NUMBER * self.objects);
        let pins = pins.as_chunks::<PIN>().0;
        // The digest covers it, so what follows refuses only what somebody made on purpose.
        let mut last = None;
        for number in order.as_chunks::<NUMBER>().0 {
            let id = pins.get(u32::from_le_bytes(*number) as usize);
            if id.is_none() || last >= id {
                return Err(Error::Invalid.into());
            }
            last = id;
        }
        let mut before = None;
        let places = rest[..PLACE * self.blocks].as_chunks::<PLACE>().0;
        let places = places.iter().map(|place| {
            let (first, at) = place.split_at(PLACE / 2);
            Ok::<_, Error>((word(first)?, word(at)?))
        });
        for next in places.chain([Ok((self.objects, self.start))]) {
            let next = next?;
            let is_right = match before {
                None => next == (0, MAGIC.len()),
                Some((first, at)) => next.0 > first && next.1 > at,
            };
            if !is_right {
                return Err(Error::Invalid.into());
            }
            before = Some(next);
        }
        Ok(())
    }
    /// The digests of some objects by number.
    fn ids(&self, from: usize, to: usize) -> Result<Cow<'_, [u8]>, Failure> {
        if from > to || to > self.objects {
            return Err(Error::Invalid.into());
        }
        self.bytes.pass(self.start + PIN * from, PIN * (to - from))
    }
    /// The digest of the object with this number, or None after the last one.
    #[cfg(feature = "dense")]
    pub fn id_if_any(&self, number: usize) -> Result<Option<Pin>, Failure> {
        let is_there = number < self.objects;
        is_there.then(|| self.id_at(number)).transpose()
    }
    /// The digest of an object while searching, which looks at the same few again and again.
    fn id(&self, number: usize) -> Result<Pin, Failure> {
        if number >= self.objects {
            return Err(Error::Invalid.into());
        }
        let bytes = self.bytes.read(self.start + PIN * number, PIN)?;
        Ok(*bytes.first_chunk().ok_or(Error::Invalid)?)
    }
    /// Number of the object at a place in the order of digests.
    fn ordered(&self, place: usize) -> Result<usize, Failure> {
        let at = self.start + PIN * self.objects + NUMBER * place;
        let bytes = self.bytes.read(at, NUMBER)?;
        Ok(u32::from_le_bytes(*bytes.first_chunk().ok_or(Error::Invalid)?) as usize)
    }
    /// First object and position of a block. The one after the last ends everything.
    fn block(&self, i: usize) -> Result<(usize, usize), Failure> {
        if i == self.blocks {
            return Ok((self.objects, self.start));
        }
        let at = self.start + ENTRY * self.objects + PLACE * i;
        let bytes = self.bytes.read(at, PLACE)?;
        let (first, at) = bytes.split_at(PLACE / 2);
        Ok((word(first)?, word(at)?))
    }
    /// Give every object of a block to `each`, with its bytes if they have its digest. The
    /// others are named as damaged.
    pub fn read_block(
        &self,
        i: usize,
        mut each: impl FnMut(Pin, Read) -> Result<(), Error>,
    ) -> Result<(), Failure> {
        let ((first, start), (next, end)) = (self.block(i)?, self.block(i + 1)?);
        let ids = self.ids(first, next)?;
        let (ids, len) = (ids.as_chunks::<PIN>().0, end.checked_sub(start));
        let bytes = self.bytes.read(start, len.ok_or(Error::Invalid)?)?;
        #[cfg(feature = "dense")]
        if bytes.first() == Some(&block::form::LATER) {
            return self.read_changes((first, &bytes), ids, each);
        }
        let unread = Cell::new(None);
        // What a chunk refers to was mostly written in the same order.
        let named = self.named(&unread);
        let places = self.places()?.map(|table| table as &dyn Places);
        let (mut left, mut ended) = (ids.iter(), Ok(()));
        let read = block::read((&bytes, ids.len()), &named, places, |bytes| {
            let id = left.next().ok_or(Error::Damaged)?;
            let is_right = pin(&bytes) == *id;
            ended = each(*id, is_right.then_some(bytes).ok_or(Error::Damaged));
            ended
        });
        ended?;
        // What could not be read says nothing about the block.
        if let Some(failure @ (Failure::Io(_) | Failure::Graph(Error::Unread))) = unread.take() {
            return Err(failure);
        }
        // Whatever stopped it, the rest of the block is gone.
        _ = read;
        left.try_for_each(|id| each(*id, Err(Error::Damaged)))?;
        Ok(())
    }
    /// The number of an object, or None if the directory does not list it.
    pub fn find(&self, id: &Pin) -> Result<Option<usize>, Failure> {
        let mut number = 0;
        let found = segment::search(self.objects, id, |place| {
            number = self.ordered(place)?;
            // The search looks at the digest only.
            Ok::<_, Failure>(segment::Entry {
                pin: self.id(number)?,
                offset: 0,
                len: 0,
            })
        })?;
        Ok(found.map(|_| number))
    }
    /// The object with this digest or the next greater one, and its number.
    #[cfg(feature = "dense")]
    pub fn find_from(&self, id: &Pin) -> Result<Option<(Pin, usize)>, Failure> {
        let mut from = (0, 0);
        segment::search_from(&mut from, self.objects, id, |place| {
            Ok::<_, Failure>(segment::Entry {
                pin: self.id(self.ordered(place)?)?,
                offset: 0,
                len: 0,
            })
        })?;
        if from.0 >= self.objects {
            return Ok(None);
        }
        let number = self.ordered(from.0)?;
        Ok(Some((self.id(number)?, number)))
    }
    /// As [`Dense::read_block`], for a block of changes. One that cannot be made does not
    /// touch the others.
    #[cfg(feature = "dense")]
    fn read_changes(
        &self,
        (first, bytes): (usize, &[u8]),
        ids: &[Pin],
        mut each: impl FnMut(Pin, Read) -> Result<(), Error>,
    ) -> Result<(), Failure> {
        let all = block::read_later(bytes).ok().flatten();
        let all = all.filter(|all| all.len() == ids.len()).unwrap_or_default();
        // Many of them rest on one before them.
        let mut made: Vec<Option<(Vec<u8>, u8)>> = vec![];
        for (i, id) in ids.iter().enumerate() {
            let make = || -> Result<(Vec<u8>, u8), Failure> {
                let change = all.get(i).ok_or(Error::Damaged)?;
                let base = (first + i).checked_sub(change.back).ok_or(Error::Damaged)?;
                let (old, depth) = match base.checked_sub(first).filter(|_| change.back > 0) {
                    Some(near) => made.get(near).cloned().flatten().ok_or(Error::Damaged)?,
                    None => self.object(base, DEEPEST)?,
                };
                if depth >= DEEPEST {
                    return Err(Error::Damaged.into());
                }
                Ok((self.apply(id, change, &old)?, depth + 1))
            };
            let found = match make() {
                Err(Failure::Graph(e)) if e != Error::Unread => None,
                found => Some(found?),
            };
            each(
                *id,
                found
                    .as_ref()
                    .map(|(made, _)| made.clone())
                    .ok_or(Error::Damaged),
            )?;
            made.push(found);
        }
        Ok(())
    }
    /// Make a chunk from its base and compare it with its digest.
    #[cfg(feature = "dense")]
    pub fn apply(&self, id: &Pin, change: &Later<'_>, old: &[u8]) -> Result<Vec<u8>, Failure> {
        let unread = Cell::new(None);
        let made = delta::apply(old, change.steps, &self.named(&unread));
        if let Some(failure @ (Failure::Io(_) | Failure::Graph(Error::Unread))) = unread.take() {
            return Err(failure);
        }
        let made = made.ok().filter(|made| pin(made) == *id);
        Ok(made.ok_or(Error::Damaged)?)
    }
    /// One of the changes of a block.
    #[cfg(feature = "dense")]
    pub fn change(block: &[u8], i: usize) -> Result<Later<'_>, Error> {
        let all = block::read_later(block).ok().flatten().unwrap_or_default();
        all.into_iter().nth(i).ok_or(Error::Damaged)
    }
    /// An object by its number, which needs at most so many others.
    #[cfg(feature = "dense")]
    fn object(&self, number: usize, left: u8) -> Result<(Vec<u8>, u8), Failure> {
        let (block, first) = self.block_of(number)?;
        let id = self.id_at(number)?;
        if let Some(bytes) = self.changes(block)? {
            let change = Self::change(&bytes, number - first)?;
            let left = left.checked_sub(1).ok_or(Error::Damaged)?;
            let base = number
                .checked_sub(change.back)
                .filter(|base| *base < number);
            let (old, depth) = self.object(base.ok_or(Error::Damaged)?, left)?;
            return Ok((self.apply(&id, &change, &old)?, depth + 1));
        }
        let mut found = None;
        self.read_block(block, |is, bytes| {
            if is == id {
                found = bytes.ok();
            }
            Ok(())
        })?;
        Ok((found.ok_or(Error::Damaged)?, 0))
    }
    /// The digest of an object by its number, for whoever goes through them in order.
    #[cfg(feature = "dense")]
    pub fn id_at(&self, number: usize) -> Result<Pin, Failure> {
        let id = self.ids(number, number.saturating_add(1))?;
        Ok(*id.first_chunk().ok_or(Error::Invalid)?)
    }
    /// The bytes of a block, if it is one of changes.
    #[cfg(feature = "dense")]
    pub fn changes(&self, block: usize) -> Result<Option<Cow<'_, [u8]>>, Failure> {
        let ((_, start), (_, end)) = (self.block(block)?, self.block(block + 1)?);
        let len = end.checked_sub(start).filter(|len| *len > 0);
        let len = len.ok_or(Error::Invalid)?;
        if *self.bytes.read(start, 1)? != [block::form::LATER] {
            return Ok(None);
        }
        self.bytes.read(start, len).map(Some)
    }
    /// The digests of objects by their numbers, and why one could not be read.
    fn named<'n>(
        &'n self,
        unread: &'n Cell<Option<Failure>>,
    ) -> impl Fn(usize) -> Option<Pin> + 'n {
        |n| match self.ids(n, n.saturating_add(1)) {
            Ok(id) => id.first_chunk().copied(),
            Err(failure) => {
                unread.set(Some(failure));
                None
            }
        }
    }
    /// Whether every object is a chunk of this map.
    #[cfg(feature = "dense")]
    pub fn holds_only(&self, map: Map) -> Result<bool, Failure> {
        for block in 0..self.blocks {
            let at = self.block(block)?.1;
            // A block of chunks says which map it is of.
            let (form, tag) = (self.bytes.read(at, 2)?, map.shape().tag);
            if *form == [block::form::CHUNKS, tag] || *form == [block::form::LATER, tag] {
                continue;
            }
            let mut is_only = true;
            self.read_block(block, |_, bytes| {
                is_only &=
                    bytes.is_ok_and(|bytes| block::place(&bytes).is_some_and(|(is, _)| is == map));
                Ok(())
            })?;
            if !is_only {
                return Ok(false);
            }
        }
        Ok(true)
    }
    /// The block that has an object, and the number of the first one there.
    pub fn block_of(&self, number: usize) -> Result<(usize, usize), Failure> {
        let (mut low, mut first, mut high) = (0, 0, self.blocks);
        while high - low > 1 {
            let middle = low + (high - low) / 2;
            match self.block(middle)?.0 {
                begins if begins <= number => (low, first) = (middle, begins),
                _ => high = middle,
            }
        }
        Ok((low, first))
    }
    /// The bytes of an object, or None if the directory does not list it.
    pub fn read(&self, id: &Pin) -> Result<Option<Vec<u8>>, Failure> {
        let Some(number) = self.find(id)? else {
            return Ok(None);
        };
        #[cfg(feature = "dense")]
        if self.changes(self.block_of(number)?.0)?.is_some() {
            return self.object(number, DEEPEST).map(|made| Some(made.0));
        }
        let mut found = None;
        self.read_block(self.block_of(number)?.0, |is, bytes| {
            if is == *id {
                found = Some(bytes?);
            }
            Ok(())
        })?;
        Ok(Some(found.ok_or(Error::Damaged)?))
    }
    /// Every object in the order in which it was written. Only one block is held.
    pub fn each(
        &self,
        mut each: impl FnMut(Pin, Vec<u8>) -> Result<(), Error>,
    ) -> Result<(), Failure> {
        (0..self.blocks).try_for_each(|i| self.read_block(i, |id, bytes| each(id, bytes?)))
    }
}
/// As many threads as this machine runs at once.
fn all_threads() -> usize {
    thread::available_parallelism().map_or(1, NonZero::get)
}
impl<B: Bytes + Sync> Dense<B> {
    /// Ask something of every block, on several threads. Blocks do not depend on each
    /// other. The answers are in order, and so is the first refusal.
    fn all<T: Send>(
        &self,
        threads: usize,
        ask: impl Fn(usize) -> Result<T, Failure> + Sync,
    ) -> Result<Vec<T>, Failure> {
        /// Blocks that a thread takes at once.
        const SHARE: usize = 64;
        let (next, is_over) = (AtomicUsize::new(0), AtomicBool::new(false));
        let done = Mutex::new(vec![]);
        let work = || {
            while !is_over.load(Relaxed) {
                let from = next.fetch_add(SHARE, Relaxed);
                if from >= self.blocks {
                    return;
                }
                let part = (from..self.blocks.min(from + SHARE)).map(&ask);
                let part = part.collect::<Result<Vec<_>, _>>();
                if part.is_err() {
                    // Everything before this one was given out already.
                    is_over.store(true, Relaxed);
                }
                let mut done = done.lock().unwrap_or_else(PoisonError::into_inner);
                done.push((from, part));
            }
        };
        let others = threads.clamp(1, self.blocks.div_ceil(SHARE).max(1)) - 1;
        thread::scope(|scope| {
            (0..others).for_each(|_| _ = thread::Builder::new().spawn_scoped(scope, work));
            work();
        });
        let mut done = done.into_inner().unwrap_or_else(PoisonError::into_inner);
        done.sort_unstable_by_key(|(from, _)| *from);
        let mut out = vec![];
        for (_, part) in done {
            out.extend(part?);
        }
        Ok(out)
    }
    /// Make every object again and compare its digest, on so many threads.
    pub fn verify(&self, threads: usize) -> Result<(), Failure> {
        let is_right = |i| self.read_block(i, |_, bytes| bytes.map(drop));
        self.all(threads, is_right).map(drop)
    }
    /// Blocks with something that cannot be made again, and the objects that are gone.
    pub fn damaged(&self) -> Result<Vec<(usize, Vec<Pin>)>, Failure> {
        let gone = |i| {
            let mut gone = vec![];
            self.read_block(i, |id, bytes| {
                gone.extend(bytes.is_err().then_some(id));
                Ok(())
            })
            .map(|()| (i, gone))
        };
        let mut all = self.all(all_threads(), gone)?;
        all.retain(|(_, gone)| !gone.is_empty());
        Ok(all)
    }
    /// The same objects in a segment `KTSEG003`, each compared with its digest.
    pub fn expand(&self) -> Result<Segment, Failure> {
        let blocks = self.all(all_threads(), |i| {
            let mut out = vec![];
            self.read_block(i, |id, bytes| {
                out.push((id, bytes?));
                Ok(())
            })?;
            Ok(out)
        })?;
        Ok(Segment::seal(blocks.into_iter().flatten().collect()))
    }
}
