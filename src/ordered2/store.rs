//! Object lookup across immutable segments, and staging of new objects.
use super::segment::{self, Entry, Segment, Verify};
use crate::snapshot::{pin, Error, Pin};
use std::{
    borrow::Cow,
    collections::{BTreeMap, BTreeSet, HashMap},
};

/// Read access to objects by digest.
pub(crate) trait Objects {
    fn get(&self, id: &Pin) -> Result<&[u8], Error>;
}
/// Immutable segments and a rebuilt directory. Segments can borrow a mapping
/// owned by the caller. The backing bytes must not change while borrowed.
#[derive(Default)]
pub struct Store<'b> {
    segments: Vec<(Cow<'b, [u8]>, Verify)>,
    index: HashMap<Pin, (usize, Entry)>,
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
    /// Distinct objects and total segment bytes.
    pub fn size(&self) -> (usize, usize) {
        let bytes = self.segments.iter().map(|(b, _)| b.len()).sum();
        (self.index.len(), bytes)
    }
    /// Copy a set of objects, rehashing each so that damage never spreads.
    pub(crate) fn pack(&self, ids: &BTreeSet<Pin>) -> Result<Segment, Error> {
        let mut objects = BTreeMap::new();
        for id in ids {
            let body = self.get(id)?;
            if pin(body) != *id {
                return Err(Error::Stale);
            }
            objects.insert(*id, body);
        }
        Ok(Segment::seal(&objects))
    }
}
impl Objects for Store<'_> {
    fn get(&self, id: &Pin) -> Result<&[u8], Error> {
        let (segment, entry) = self.index.get(id).ok_or(Error::Missing)?;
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
    new: BTreeMap<Pin, Vec<u8>>,
}
impl<'s> Stage<'s> {
    pub fn new(store: &'s Store<'s>) -> Self {
        Self {
            store,
            new: BTreeMap::new(),
        }
    }
    pub fn put(&mut self, bytes: Vec<u8>) -> Pin {
        let id = pin(&bytes);
        if !self.store.index.contains_key(&id) {
            self.new.entry(id).or_insert(bytes);
        }
        id
    }
    pub fn seal(self) -> Segment {
        Segment::seal(&self.new)
    }
}
impl Objects for Stage<'_> {
    fn get(&self, id: &Pin) -> Result<&[u8], Error> {
        match self.new.get(id) {
            Some(bytes) => Ok(bytes),
            None => self.store.get(id),
        }
    }
}
