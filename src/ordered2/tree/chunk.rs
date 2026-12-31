//! One node of a map: sorted keys and values in compact columns.
use super::{Key, Shape, WORDS};
use crate::{
    ordered2::{
        store::Objects,
        wire::{Kind, Reader, Writer, PIN, WORD},
    },
    Error, Pin,
};
use std::{cmp::Ordering, ops::Range};

/// Entries per chunk, bounded so that adversarial keys stay cheap.
pub(super) const MAX_ENTRIES: usize = 128;
/// Third detail byte. Any other column layout is refused. The header has a
/// width for every word that a key can have, so longer keys are another layout.
const fn encoding<const W: usize>() -> u8 {
    match W {
        WORDS => 1,
        _ => 2,
    }
}

/// Unsigned numbers stored as fixed-width distances from a base. The width is
/// the fewest whole bytes that hold every distance, so it follows from the
/// entries. A constant column stores nothing per entry.
#[derive(Clone, Copy, Default)]
struct Column {
    base: u64,
    start: u32,
    width: u8,
}
impl Column {
    fn width_of(span: u64) -> usize {
        (u64::BITS - span.leading_zeros()).div_ceil(u8::BITS) as usize
    }
    fn get(&self, bytes: &[u8], i: usize) -> Result<u64, Error> {
        if self.width == 0 {
            return Ok(self.base);
        }
        let width = usize::from(self.width);
        let tail = bytes
            .get(self.start as usize + i * width..)
            .ok_or(Error::Invalid)?;
        let distance = match tail.first_chunk() {
            Some(word) => u64::from_le_bytes(*word) & (u64::MAX >> (u64::BITS - 8 * width as u32)),

            None => {
                let mut word = [0; WORD];
                let part = tail.get(..width).ok_or(Error::Invalid)?;
                word[..width].copy_from_slice(part);
                u64::from_le_bytes(word)
            }
        };
        self.base.checked_add(distance).ok_or(Error::Invalid)
    }
}
/// Borrowed chunk. Bounds are checked on access. Full order is an audit check.
#[derive(Clone, Copy)]
pub(crate) struct Chunk<'a, const W: usize = WORDS> {
    bytes: &'a [u8],
    keys: [Column; W],
    words: u8,
    /// End of each value. Zero width means every value has the same length.
    ends: Column,
    values: u32,
    pub level: u8,
    pub len: usize,
    /// Every key here must follow this one, which ends the chunk before.
    after: Option<Key<W>>,
}
impl<'a, const W: usize> Chunk<'a, W> {
    pub fn open(bytes: &'a [u8], shape: Shape<W>) -> Result<Self, Error> {
        let ([tag, level, encoding], mut r) = Reader::detailed(bytes, Kind::Chunk)?;
        if encoding != self::encoding::<W>() {
            return Err(Error::Unsupported);
        }
        let len = r.u32()? as usize;
        let mut c = Self {
            bytes,
            keys: [Column::default(); W],
            words: shape.width as u8,
            ends: Column::default(),
            values: 0,
            level,
            len,
            after: None,
        };
        for column in c.keys.iter_mut().chain([&mut c.ends]) {
            column.width = r.byte()?;
            if usize::from(column.width) > WORD {
                return Err(Error::Invalid);
            }
        }
        if c.keys[shape.width..].iter().any(|k| k.width != 0) {
            return Err(Error::Invalid);
        }
        for column in &mut c.keys[..shape.width] {
            column.base = r.u64()?;
        }
        if len > MAX_ENTRIES || (len == 0 && level > 0) || tag != shape.tag {
            return Err(Error::Invalid);
        }
        let mut start = u32::try_from(bytes.len() - r.rest().len()).map_err(|_| Error::Limit)?;
        for column in c.keys.iter_mut().chain([&mut c.ends]) {
            column.start = start;
            start += u32::from(column.width) * len as u32;
        }
        c.values = start;
        let size = bytes
            .len()
            .checked_sub(start as usize)
            .ok_or(Error::Invalid)?;
        let valid = match (len, c.ends.width) {
            (0, _) => size == 0,
            (_, 0) => size % len == 0,
            _ => c.ends.get(bytes, len - 1)? as usize == size,
        };
        valid.then_some(c).ok_or(Error::Invalid)
    }
    /// Open the child of a chunk at a known level. Levels strictly decrease
    /// and children are never empty, so every descent ends. A child ends with
    /// the key its parent gives, so a key that led here is not after its end.
    pub fn child(
        store: &'a impl Objects,
        link: &Link<W>,
        shape: Shape<W>,
        level: u8,
    ) -> Result<Self, Error> {
        let c = Self::open(store.get(&link.pin)?, shape)?;
        (c.level == level && c.len > 0 && c.key(c.len - 1)? == link.last)
            .then_some(c)
            .ok_or(Error::Invalid)
    }
    /// Open a child on the way through a map. Its keys must lie between the
    /// chunk before it and the end its parent gives. A walk in key order can
    /// then never meet a chunk twice, however a map was forged.
    pub fn below(&self, store: &'a impl Objects, shape: Shape<W>, i: usize) -> Result<Self, Error> {
        let level = self.level.checked_sub(1).ok_or(Error::Invalid)?;
        let link = self.link(i)?;
        let after = match i.checked_sub(1) {
            Some(previous) => Some(self.key(previous)?),
            None => self.after,
        };
        let child = Self::child(store, &link, shape, level)?;
        let first = child.key(0)?;
        (after.is_none_or(|after| after < first) && first <= link.last)
            .then_some(Self { after, ..child })
            .ok_or(Error::Invalid)
    }
    pub fn key(&self, i: usize) -> Result<Key<W>, Error> {
        let mut key = [0; W];
        for (word, column) in key.iter_mut().zip(&self.keys[..self.words.into()]) {
            *word = column.get(self.bytes, i)?;
        }
        Ok(key)
    }
    pub fn value(&self, i: usize) -> Result<&'a [u8], Error> {
        Ok(&self.bytes[self.span(i)?])
    }
    /// Where a value lies in the bytes of this chunk.
    pub fn span(&self, i: usize) -> Result<Range<usize>, Error> {
        let first = self.values as usize;
        let size = self.bytes.len() - first;
        let (start, end) = match (self.ends.width, i) {
            (0, _) => {
                let each = size / self.len.max(1);
                (i * each, (i + 1) * each)
            }
            (_, 0) => (0, self.ends.get(self.bytes, 0)? as usize),
            _ => (
                self.ends.get(self.bytes, i - 1)? as usize,
                self.ends.get(self.bytes, i)? as usize,
            ),
        };
        (start <= end && end <= size)
            .then_some(first + start..first + end)
            .ok_or(Error::Invalid)
    }
    /// Order of a stored key against another, reading no more words than needed.
    fn compare(&self, i: usize, key: &Key<W>) -> Result<Ordering, Error> {
        for (column, word) in self.keys[..self.words.into()].iter().zip(key) {
            let order = column.get(self.bytes, i)?.cmp(word);
            if order.is_ne() {
                return Ok(order);
            }
        }
        Ok(Ordering::Equal)
    }
    /// First entry whose key is at least the requested one.
    pub fn lower(&self, key: &Key<W>) -> Result<usize, Error> {
        let (mut lo, mut hi) = (0, self.len);
        while lo < hi {
            let mid = lo + (hi - lo) / 2;
            if self.compare(mid, key)?.is_lt() {
                lo = mid + 1
            } else {
                hi = mid
            }
        }
        Ok(lo)
    }
    pub fn link(&self, i: usize) -> Result<Link<W>, Error> {
        Link::decode(self.key(i)?, self.value(i)?)
    }
    /// Leaf entries below this chunk.
    pub fn total(&self) -> Result<u64, Error> {
        if self.level == 0 {
            return Ok(self.len as u64);
        }
        (0..self.len).try_fold(0u64, |n, i| {
            n.checked_add(self.link(i)?.count).ok_or(Error::Invalid)
        })
    }
}
/// A parent's reference to a child, keyed by the child's last key.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct Link<const W: usize = WORDS> {
    pub last: Key<W>,
    pub pin: Pin,
    pub count: u64,
}
impl<const W: usize> Link<W> {
    pub fn encode(&self) -> [u8; PIN + WORD] {
        let mut b = [0; PIN + WORD];
        b[..PIN].copy_from_slice(&self.pin);
        b[PIN..].copy_from_slice(&self.count.to_le_bytes());
        b
    }
    pub fn decode(last: Key<W>, value: &[u8]) -> Result<Self, Error> {
        let mut r = Reader::new(value);
        let (pin, count) = (r.pin()?, r.u64()?);
        r.finish()?;
        Ok(Self { last, pin, count })
    }
}
/// Owned entries of a chunk under construction.
#[derive(Default)]
pub(crate) struct Entries<const W: usize = WORDS> {
    keys: Vec<Key<W>>,
    ends: Vec<u32>,
    values: Vec<u8>,
}
impl<const W: usize> Entries<W> {
    pub fn len(&self) -> usize {
        self.keys.len()
    }
    pub fn last(&self) -> Option<Key<W>> {
        self.keys.last().copied()
    }
    pub fn push(&mut self, key: Key<W>, value: &[u8]) -> Result<(), Error> {
        self.values.extend(value);
        let end = u32::try_from(self.values.len()).map_err(|_| Error::Limit)?;
        self.keys.push(key);
        self.ends.push(end);
        Ok(())
    }
    pub fn clear(&mut self) {
        self.keys.clear();
        self.ends.clear();
        self.values.clear();
    }
    fn is_uniform(&self) -> bool {
        let size = self.ends.first().copied().unwrap_or(0);
        self.ends.windows(2).all(|w| w[1] - w[0] == size)
    }
    pub fn encode(&self, shape: Shape<W>, level: u8) -> Vec<u8> {
        let mut bases = [0; W];
        let mut widths = [0; W];
        for i in 0..shape.width {
            let column = || self.keys.iter().map(|k| k[i]);
            bases[i] = column().min().unwrap_or(0);
            widths[i] = Column::width_of(column().max().unwrap_or(0) - bases[i]);
        }
        let end = match self.is_uniform() {
            true => 0,
            false => Column::width_of(self.values.len() as u64),
        };
        let mut w = Writer::detailed(Kind::Chunk, [shape.tag, level, encoding::<W>()]);
        w.u32(self.keys.len() as u32);
        widths.iter().chain([&end]).for_each(|n| w.byte(*n as u8));
        bases[..shape.width].iter().for_each(|base| w.u64(*base));
        for i in 0..shape.width {
            for key in &self.keys {
                w.uint(key[i] - bases[i], widths[i]);
            }
        }
        for value in &self.ends {
            w.uint((*value).into(), end);
        }
        w.raw(&self.values);
        w.finish()
    }
}
