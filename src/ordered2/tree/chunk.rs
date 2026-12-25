//! One node of a map: sorted keys, offsets and values.
use super::{Key, Shape, WORDS};
use crate::{
    ordered2::{
        store::Objects,
        wire::{Kind, Reader, Writer, HEADER, PIN, WORD},
    },
    snapshot::{Error, Pin},
};

/// Entries per chunk, bounded so that adversarial keys stay cheap.
pub(super) const MAX_ENTRIES: usize = 128;
const OFFSET: usize = size_of::<u32>();
/// Object header, entry count and one reserved field.
const KEYS: usize = HEADER + 2 * OFFSET;

/// Borrowed chunk. Bounds are checked on access. Full order is an audit check.
#[derive(Clone, Copy)]
pub(super) struct Chunk<'a> {
    bytes: &'a [u8],
    width: usize,
    pub level: u8,
    pub len: usize,
}
impl<'a> Chunk<'a> {
    pub fn open(bytes: &'a [u8], shape: Shape) -> Result<Self, Error> {
        let ([tag, level, detail], mut r) = Reader::detailed(bytes, Kind::Chunk)?;
        let (len, reserved) = (r.u32()? as usize, r.u32()?);
        let c = Self {
            bytes,
            width: shape.width,
            level,
            len,
        };
        let valid = tag == shape.tag
            && detail == 0
            && reserved == 0
            && len <= MAX_ENTRIES
            && (len > 0 || level == 0)
            && c.offset(0)? == 0
            && c.values() + c.offset(len)? == bytes.len();
        valid.then_some(c).ok_or(Error::Invalid)
    }
    /// Open the child of a chunk at a known level. Levels strictly decrease
    /// and children are never empty, so every descent ends.
    pub fn child(
        store: &'a impl Objects,
        link: &Link,
        shape: Shape,
        level: u8,
    ) -> Result<Self, Error> {
        let c = Self::open(store.get(&link.pin)?, shape)?;
        (c.level == level && c.len > 0)
            .then_some(c)
            .ok_or(Error::Invalid)
    }
    fn at(&self, offset: usize) -> Result<Reader<'a>, Error> {
        self.bytes
            .get(offset..)
            .map(Reader::new)
            .ok_or(Error::Invalid)
    }
    fn offsets(&self) -> usize {
        KEYS + WORD * self.width * self.len
    }
    fn values(&self) -> usize {
        self.offsets() + OFFSET * (self.len + 1)
    }
    fn offset(&self, i: usize) -> Result<usize, Error> {
        Ok(self.at(self.offsets() + OFFSET * i)?.u32()? as usize)
    }
    pub fn key(&self, i: usize) -> Result<Key, Error> {
        let mut r = self.at(KEYS + WORD * self.width * i)?;
        let mut key = [0; WORDS];
        for word in &mut key[..self.width] {
            *word = r.u64()?;
        }
        Ok(key)
    }
    pub fn value(&self, i: usize) -> Result<&'a [u8], Error> {
        let (start, end) = (self.offset(i)?, self.offset(i + 1)?);
        self.bytes[self.values()..]
            .get(start..end)
            .ok_or(Error::Invalid)
    }
    /// First entry whose key is at least the requested one.
    pub fn lower(&self, key: &Key) -> Result<usize, Error> {
        let (mut lo, mut hi) = (0, self.len);
        while lo < hi {
            let mid = lo + (hi - lo) / 2;
            if self.key(mid)? < *key {
                lo = mid + 1
            } else {
                hi = mid
            }
        }
        Ok(lo)
    }
    pub fn link(&self, i: usize) -> Result<Link, Error> {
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
pub(super) struct Link {
    pub last: Key,
    pub pin: Pin,
    pub count: u64,
}
impl Link {
    pub fn encode(&self) -> [u8; PIN + WORD] {
        let mut b = [0; PIN + WORD];
        b[..PIN].copy_from_slice(&self.pin);
        b[PIN..].copy_from_slice(&self.count.to_le_bytes());
        b
    }
    pub fn decode(last: Key, value: &[u8]) -> Result<Self, Error> {
        let mut r = Reader::new(value);
        let (pin, count) = (r.pin()?, r.u64()?);
        r.finish()?;
        Ok(Self { last, pin, count })
    }
}
/// Owned entries of a chunk under construction.
#[derive(Default)]
pub(super) struct Entries {
    keys: Vec<Key>,
    ends: Vec<u32>,
    values: Vec<u8>,
}
impl Entries {
    pub fn len(&self) -> usize {
        self.keys.len()
    }
    pub fn last(&self) -> Option<Key> {
        self.keys.last().copied()
    }
    pub fn push(&mut self, key: Key, value: &[u8]) -> Result<(), Error> {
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
    pub fn encode(&self, shape: Shape, level: u8) -> Vec<u8> {
        let mut w = Writer::detailed(Kind::Chunk, [shape.tag, level, 0]);
        w.u32(self.keys.len() as u32);
        w.u32(0);
        for word in self.keys.iter().flat_map(|k| &k[..shape.width]) {
            w.u64(*word);
        }
        w.u32(0);
        for end in &self.ends {
            w.u32(*end);
        }
        w.raw(&self.values);
        w.finish()
    }
}
