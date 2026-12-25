//! Object lookup across immutable segments, and staging of new objects.
use super::{
    failure::Failure,
    segment::{self, Entry, Mounted, Segment, Verify},
};
use crate::snapshot::{pin, Error, Pin};
use std::{
    borrow::Cow,
    collections::HashMap,
    hash::{BuildHasherDefault, Hasher},
    io::Write,
};

/// Read access to objects by digest.
pub(crate) trait Objects {
    fn get(&self, id: &Pin) -> Result<&[u8], Error>;
}
/// Accepts new objects and names them.
pub(crate) trait Sink {
    fn put(&mut self, bytes: Vec<u8>) -> Pin;
}
/// Names objects without keeping them.
pub(crate) struct Digests;
impl Sink for Digests {
    fn put(&mut self, bytes: Vec<u8>) -> Pin {
        pin(&bytes)
    }
}
/// Digests are already uniform, so their first word is a sufficient hash.
#[derive(Default)]
struct Prefix(u64);
impl Hasher for Prefix {
    fn write(&mut self, bytes: &[u8]) {
        if let Some(word) = bytes.first_chunk() {
            self.0 = u64::from_le_bytes(*word);
        }
    }
    // Arrays hash their constant length first. It carries no information.
    fn write_usize(&mut self, _: usize) {}
    fn finish(&self) -> u64 {
        self.0
    }
}
type ByPin<T> = HashMap<Pin, T, BuildHasherDefault<Prefix>>;

/// Immutable segments and a rebuilt directory. Segments can borrow a mapping
/// owned by the caller. The backing bytes must not change while borrowed.
#[derive(Default)]
pub struct Store<'b> {
    segments: Vec<(Cow<'b, [u8]>, Verify)>,
    index: ByPin<(usize, Entry)>,
    mounted: Vec<Mounted<'b>>,
}
impl<'b> Store<'b> {
    /// An empty store.
    pub fn new() -> Self {
        Self::default()
    }
    /// Admit a segment under an independently retained pin.
    pub fn attach(
        &mut self,
        bytes: impl Into<Cow<'b, [u8]>>,
        expected: Pin,
        verify: Verify,
    ) -> Result<(), Error> {
        let bytes = bytes.into();
        let entries = segment::open(&bytes, expected, verify)?;
        self.insert(bytes, entries, verify);
        Ok(())
    }
    /// Read a large segment in place, for example through a memory mapping.
    ///
    /// Only the header is read here, so the cost does not depend on size.
    /// Each object is hashed when first used. The bytes must not change
    /// afterwards. Damage surfaces as a refused read, not at this call.
    pub fn mount(&mut self, bytes: impl AsRef<[u8]> + Send + Sync + 'b) -> Result<(), Error> {
        self.mounted.push(Mounted::open(Box::new(bytes))?);
        Ok(())
    }
    /// Admit a segment sealed in this process. Its bodies were just hashed.
    pub(crate) fn admit(&mut self, segment: Segment) -> Result<(), Error> {
        let entries = segment::open(segment.bytes(), segment.pin(), Verify::OnRead)?;
        self.insert(Cow::Owned(segment.into_bytes()), entries, Verify::Now);
        Ok(())
    }
    fn insert(&mut self, bytes: Cow<'b, [u8]>, entries: Vec<Entry>, verify: Verify) {
        let segment = self.segments.len();
        self.segments.push((bytes, verify));
        for e in entries {
            self.index.entry(e.pin).or_insert((segment, e));
        }
    }
    /// Stored objects and total segment bytes. An object held by both a
    /// mounted segment and another one counts twice.
    pub fn size(&self) -> (usize, usize) {
        let attached: usize = self.segments.iter().map(|(b, _)| b.len()).sum();
        let mounted: usize = self.mounted.iter().map(Mounted::size).sum();
        let objects = self.mounted.iter().map(Mounted::len).sum::<usize>() + self.index.len();
        (objects, attached + mounted)
    }
    fn contains(&self, id: &Pin) -> bool {
        self.index.contains_key(id) || self.mounted.iter().any(|m| m.find(id).is_some())
    }
    fn length(&self, id: &Pin) -> Result<usize, Error> {
        if let Some((_, entry)) = self.index.get(id) {
            return Ok(entry.len);
        }
        let found = self.mounted.iter().find_map(|m| m.find(id));
        found.map(|(_, entry)| entry.len).ok_or(Error::Missing)
    }
    /// Write distinct objects as one segment, bodies in the given order, and
    /// return its pin. Each body is rehashed so that damage never spreads.
    pub(crate) fn pack(&self, ids: &[Pin], out: &mut impl Write) -> Result<Pin, Failure> {
        let sizes = ids
            .iter()
            .map(|id| Ok((*id, self.length(id)?)))
            .collect::<Result<Vec<_>, Error>>()?;
        let (directory, _) = segment::directory(&sizes);
        out.write_all(&directory)?;
        for (id, len) in sizes {
            let body = self.get(&id)?;
            if body.len() != len || pin(body) != id {
                return Err(Error::Stale.into());
            }
            segment::append(out, body)?;
        }
        Ok(pin(&directory))
    }
}
impl Objects for Store<'_> {
    fn get(&self, id: &Pin) -> Result<&[u8], Error> {
        let Some((segment, entry)) = self.index.get(id) else {
            let found = self.mounted.iter().find_map(|m| Some((m, m.find(id)?)));
            let (mounted, (i, entry)) = found.ok_or(Error::Missing)?;
            return mounted.body(i, &entry);
        };
        let (bytes, verify) = &self.segments[*segment];
        let body = entry.body(bytes);
        if *verify == Verify::OnRead && pin(body) != *id {
            return Err(Error::Stale);
        }
        Ok(body)
    }
}
/// New objects awaiting one segment. Objects already stored are shared.
pub(crate) struct Stage<'s> {
    store: &'s Store<'s>,
    /// In the order they were made, which keeps related objects together.
    new: Vec<(Pin, Vec<u8>)>,
    positions: ByPin<usize>,
}
impl<'s> Stage<'s> {
    pub fn new(store: &'s Store<'s>) -> Self {
        Self {
            store,
            new: vec![],
            positions: ByPin::default(),
        }
    }
    pub fn seal(self) -> Segment {
        Segment::seal(self.new)
    }
}
impl Sink for Stage<'_> {
    fn put(&mut self, bytes: Vec<u8>) -> Pin {
        let id = pin(&bytes);
        if !self.positions.contains_key(&id) && !self.store.contains(&id) {
            self.positions.insert(id, self.new.len());
            self.new.push((id, bytes));
        }
        id
    }
}
impl Objects for Stage<'_> {
    fn get(&self, id: &Pin) -> Result<&[u8], Error> {
        match self.positions.get(id) {
            Some(i) => Ok(&self.new[*i].1),
            None => self.store.get(id),
        }
    }
}
