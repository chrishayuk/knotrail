//! Immutable files of content-addressed objects.
use super::wire::{Reader, Writer, PIN, WORD};
use crate::snapshot::{pin, Error, Pin};
use std::collections::BTreeMap;

const MAGIC: &[u8; 8] = b"KTSEG002";
/// Magic, object count, total length and one reserved word.
const HEADER: usize = MAGIC.len() + 3 * WORD;
/// Digest, offset and length.
const ENTRY: usize = PIN + 2 * WORD;

/// When the object bodies of a segment are hashed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verify {
    /// Hash every body before the segment is admitted.
    Now,
    /// Admit the directory only, then hash each body on every read.
    OnRead,
}
/// Position of one object inside a segment.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Entry {
    pub pin: Pin,
    pub offset: usize,
    pub len: usize,
}
impl Entry {
    pub fn body<'a>(&self, segment: &'a [u8]) -> &'a [u8] {
        &segment[self.offset..self.offset + self.len]
    }
}
/// A sealed set of objects. The pin covers the directory, which names the
/// digest, position and length of every body.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Segment {
    pin: Pin,
    bytes: Vec<u8>,
}
impl Segment {
    /// Identity to retain independently of the bytes.
    pub fn pin(&self) -> Pin {
        self.pin
    }
    /// The complete immutable file contents.
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }
    pub(crate) fn into_bytes(self) -> Vec<u8> {
        self.bytes
    }
    /// Lay out objects in digest order. Equal sets give equal bytes.
    pub(crate) fn seal<B: AsRef<[u8]>>(objects: &BTreeMap<Pin, B>) -> Self {
        let padded = |b: &B| b.as_ref().len().next_multiple_of(WORD);
        let start = HEADER + ENTRY * objects.len();
        let total = start + objects.values().map(padded).sum::<usize>();
        let mut w = Writer::new();
        w.raw(MAGIC);
        w.u64(objects.len() as u64);
        w.u64(total as u64);
        w.u64(0);
        let mut offset = start;
        for (id, body) in objects {
            w.raw(id);
            w.u64(offset as u64);
            w.u64(body.as_ref().len() as u64);
            offset += padded(body);
        }
        let mut bytes = w.finish();
        let id = pin(&bytes);
        bytes.reserve_exact(total - start);
        for body in objects.values() {
            bytes.extend(body.as_ref());
            bytes.resize(bytes.len().next_multiple_of(WORD), 0);
        }
        Self { pin: id, bytes }
    }
}
/// Check a segment against its pin and return its directory. There is exactly
/// one valid layout for a set of objects.
pub(crate) fn open(bytes: &[u8], expected: Pin, verify: Verify) -> Result<Vec<Entry>, Error> {
    let mut r = Reader::new(bytes);
    if r.raw(MAGIC.len()).ok() != Some(MAGIC) {
        return Err(Error::Unsupported);
    }
    let (count, total, reserved) = (r.size()?, r.size()?, r.u64()?);
    let start = count
        .checked_mul(ENTRY)
        .and_then(|n| n.checked_add(HEADER))
        .filter(|n| *n <= bytes.len())
        .ok_or(Error::Invalid)?;
    if pin(&bytes[..start]) != expected {
        return Err(Error::Stale);
    }
    if total != bytes.len() || reserved != 0 {
        return Err(Error::Invalid);
    }
    let mut entries: Vec<Entry> = Vec::with_capacity(count);
    let mut offset = start;
    for _ in 0..count {
        let entry = Entry {
            pin: r.pin()?,
            offset: r.size()?,
            len: r.size()?,
        };
        let end = offset.checked_add(entry.len).ok_or(Error::Invalid)?;
        let next = end.checked_next_multiple_of(WORD).ok_or(Error::Invalid)?;
        let padding = bytes.get(end..next).ok_or(Error::Invalid)?;
        let ascending = entries.last().is_none_or(|e| e.pin < entry.pin);
        if !ascending || entry.offset != offset || padding.iter().any(|b| *b != 0) {
            return Err(Error::Invalid);
        }
        if verify == Verify::Now && pin(entry.body(bytes)) != entry.pin {
            return Err(Error::Stale);
        }
        entries.push(entry);
        offset = next;
    }
    (offset == bytes.len())
        .then_some(entries)
        .ok_or(Error::Invalid)
}
