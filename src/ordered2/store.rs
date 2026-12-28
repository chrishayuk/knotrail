//! Object lookup across immutable segments, and staging of new objects.
use super::{
    failure::Failure,
    outside::Outside,
    segment::{self, Entry, Mounted, Segment, Verify},
};
use crate::{pin, Error, Pin};
use std::{
    borrow::Cow,
    collections::HashMap,
    fmt,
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
pub(crate) struct Prefix(u64);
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
pub(crate) type ByPin<T> = HashMap<Pin, T, BuildHasherDefault<Prefix>>;

struct Attached<'b> {
    bytes: Cow<'b, [u8]>,
    verify: Verify,
}

/// Immutable segments and a rebuilt directory. Segments can borrow a mapping
/// owned by the caller. The backing bytes must not change while borrowed.
#[derive(Default)]
pub struct Store<'b> {
    segments: Vec<Attached<'b>>,
    index: ByPin<(usize, Entry)>,
    mounted: Vec<Mounted<'b>>,
    /// What a repository holds besides, read when it is asked for.
    outside: Option<Outside>,
}
impl fmt::Debug for Store<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (objects, bytes) = self.size();
        f.debug_struct("Store")
            .field("objects", &objects)
            .field("bytes", &bytes)
            .finish_non_exhaustive()
    }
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
    /// Look there for everything that is not here.
    #[cfg(feature = "sqlite")]
    pub(crate) fn read_from(&mut self, outside: Outside) {
        self.outside = Some(outside);
    }
    /// Admit a segment sealed in this process. Its bodies were just hashed.
    pub(crate) fn admit(&mut self, segment: Segment) -> Result<(), Error> {
        let pin = segment.pin();
        let entries = segment::open(segment.bytes(), pin, Verify::OnRead)?;
        self.insert(Cow::Owned(segment.into_bytes()), entries, Verify::Now);
        Ok(())
    }
    fn insert(&mut self, bytes: Cow<'b, [u8]>, entries: Vec<Entry>, verify: Verify) {
        let segment = self.segments.len();
        self.segments.push(Attached { bytes, verify });
        for e in entries {
            self.index.entry(e.pin).or_insert((segment, e));
        }
    }
    /// Stored objects and total segment bytes. An object that several segments
    /// hold can count more than once.
    pub fn size(&self) -> (usize, usize) {
        let attached: usize = self.segments.iter().map(|s| s.bytes.len()).sum();
        let mounted: usize = self.mounted.iter().map(Mounted::size).sum();
        let in_mounted: usize = self.mounted.iter().map(Mounted::len).sum();
        let (outside, more) = self.outside.as_ref().map_or((0, 0), Outside::size);
        let objects = in_mounted + self.index.len() + outside;
        (objects, attached + mounted + more)
    }
    /// The length of an object, or None if it is not here.
    fn length(&self, id: &Pin) -> Result<Option<usize>, Error> {
        if let Some((_, entry)) = self.index.get(id) {
            return Ok(Some(entry.len));
        }
        let mounted = self.mounted.iter().find_map(|m| m.find(id));
        match (mounted, &self.outside) {
            (Some((_, entry)), _) => Ok(Some(entry.len)),
            (None, Some(outside)) => outside.length(id),
            (None, None) => Ok(None),
        }
    }
    /// Write distinct objects as one segment, bodies in the given order, and
    /// return its pin. Each body is rehashed so that damage never spreads.
    pub(crate) fn pack(&self, ids: &[Pin], out: &mut impl Write) -> Result<Pin, Failure> {
        let sizes = ids
            .iter()
            .map(|id| Ok((*id, self.length(id)?.ok_or(Error::Missing)?)))
            .collect::<Result<Vec<_>, Error>>()?;
        let (directory, _) = segment::directory(&sizes);
        out.write_all(&directory)?;
        for (id, len) in sizes {
            let body = self.get(&id)?;
            if body.len() != len || pin(body) != id {
                return Err(Error::Damaged.into());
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
            return match (found, &self.outside) {
                (Some((mounted, (i, entry))), _) => mounted.body(i, &entry),
                (None, Some(outside)) => outside.get(id),
                (None, None) => Err(Error::Missing),
            };
        };
        let segment = &self.segments[*segment];
        let body = entry.body(&segment.bytes);
        if segment.verify == Verify::OnRead && pin(body) != *id {
            return Err(Error::Damaged);
        }
        Ok(body)
    }
}
/// An object that a commit needs and did not bring, because the store that
/// prepared it had it already.
#[derive(Clone, Debug)]
#[cfg_attr(not(feature = "sqlite"), allow(dead_code))]
pub(crate) struct Shared {
    pub pin: Pin,
    pub bytes: Vec<u8>,
}
/// New objects awaiting one segment. Objects already stored are shared.
pub(crate) struct Stage<'s> {
    store: &'s Store<'s>,
    /// In the order they were made, which keeps related objects together.
    new: Vec<(Pin, Vec<u8>)>,
    positions: ByPin<usize>,
    /// Made again although the store has them. Whoever publishes them has to know
    /// whether they are published already.
    shared: ByPin<Vec<u8>>,
}
impl<'s> Stage<'s> {
    pub fn new(store: &'s Store<'s>) -> Self {
        Self {
            store,
            new: vec![],
            positions: ByPin::default(),
            shared: ByPin::default(),
        }
    }
    /// Take back an object that nothing refers to after all. A segment holds
    /// only what its commit needs, so compaction never drops part of one.
    ///
    /// Only for what lies above the final root of a map. No other part of the
    /// graph can refer to that: chunks name their map, and each map is updated
    /// once.
    pub fn discard(&mut self, id: &Pin) {
        self.shared.remove(id);
        if let Some(i) = self.positions.remove(id) {
            self.new.remove(i);
            for later in self.positions.values_mut().filter(|at| **at > i) {
                *later -= 1;
            }
        }
    }
    pub fn seal(self) -> (Segment, Vec<Shared>) {
        let shared = self.shared.into_iter();
        let shared = shared.map(|(pin, bytes)| Shared { pin, bytes });
        let mut shared: Vec<_> = shared.collect();
        shared.sort_unstable_by_key(|s| s.pin);
        (Segment::seal(self.new), shared)
    }
}
impl Sink for Stage<'_> {
    fn put(&mut self, bytes: Vec<u8>) -> Pin {
        let id = pin(&bytes);
        if self.positions.contains_key(&id) || self.shared.contains_key(&id) {
            return id;
        }
        match self.store.length(&id) {
            Ok(Some(_)) => {
                self.shared.insert(id, bytes);
            }
            // If the store cannot tell, a second copy does no harm.
            Ok(None) | Err(_) => {
                self.positions.insert(id, self.new.len());
                self.new.push((id, bytes));
            }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_discarded_object_leaves_the_others_where_they_are() {
        let mut store = Store::new();
        store
            .admit(Segment::seal(vec![(pin(b"old"), b"old".to_vec())]))
            .unwrap();
        let bodies: [&[u8]; 4] = [b"a", b"bc", b"old", b"def"];
        for gone in bodies {
            let mut stage = Stage::new(&store);
            let pins = bodies.map(|body| stage.put(body.to_vec()));
            stage.discard(&pin(gone));
            for (pin, body) in pins.iter().zip(bodies) {
                // The store still has its own.
                let expected = (body != gone || body == b"old").then_some(body);
                assert_eq!(stage.get(pin).ok(), expected);
            }
            // It can come back.
            assert_eq!(stage.put(gone.to_vec()), pin(gone));
            assert_eq!(stage.get(&pin(gone)), Ok(gone));
            stage.discard(&pin(gone));
            let (segment, shared) = stage.seal();
            let held = segment::open(segment.bytes(), segment.pin(), Verify::Now).unwrap();
            let held = held
                .iter()
                .map(|e| e.pin)
                .chain(shared.iter().map(|s| s.pin));
            let mut held: Vec<_> = held.collect();
            let mut left: Vec<_> = pins.into_iter().filter(|p| *p != pin(gone)).collect();
            held.sort_unstable();
            left.sort_unstable();
            assert_eq!(held, left);
        }
    }
}
