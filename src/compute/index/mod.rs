//! Indexes that are kept beside a graph, so that a session need not ask the
//! consumer about every occurrence.
//!
//! | Index | Map | Key | Value |
//! |---|---|---|---|
//! | Declared | `D` | Occurrence | Longest delay, topics, watched topics |
//! | | `T` | Topic (four words), had or watched, occurrence | Nothing |
//! | | `L` | Longest delay counted down from the largest number, occurrence | Nothing |
//! | Order | `H` | Occurrence | Height, and whether its provenance is needed |
//!
//! The maps are trees of chunks like those of a graph, and their objects go into
//! segments like those of a graph. A root object names the state of the graph and
//! the version of the operations that the index describes.
//!
//! **None of this is history.** Roots have a kind of their own and the maps have
//! letters of their own. No commit names either, so an audit of a graph never
//! meets them and compaction leaves them out. Whoever wants to keep an index
//! through a compaction copies it with `extract`.
mod base;
mod declared;
mod entry;
mod heights;
#[cfg(test)]
mod tests;

pub(super) use base::{Base, Reader};
pub use declared::DeclaredIndex;
pub(super) use entry::Side;
pub use heights::OrderIndex;

use crate::{
    ordered2::{
        store::{Objects as Stored, Sink, Stage},
        tree::{self, Key, MapBuilder, Shape},
        wire::{Kind, Reader as Bytes, Writer},
        Failure, Segment, Store,
    },
    Error, Pin,
};
use std::collections::HashSet;

/// A new index. Admit it to the store of its graph, or keep its segment beside
/// those of the graph, and retain its pin.
///
/// If one is lost, opening asks about every occurrence again, and no answer changes. A
/// session that runs with it and reads it on use is refused with [`Error::Incomplete`], until
/// it is opened again.
#[derive(Clone, Debug)]
pub struct Index {
    pin: Pin,
    segment: Segment,
}
impl Index {
    fn seal<const N: usize>(mut stage: Stage<'_>, root: &Root<N>) -> Self {
        let pin = stage.put(root.encode());
        Self {
            pin,
            segment: stage.seal().0,
        }
    }
    /// What to open it by.
    pub fn pin(&self) -> Pin {
        self.pin
    }
    /// Its objects that were not in the store.
    pub fn segment(&self) -> &Segment {
        &self.segment
    }
    /// Add the new objects to the store that it was made from.
    pub fn admit(self, store: &mut Store<'_>) -> Result<Pin, Error> {
        store.admit(self.segment)?;
        Ok(self.pin)
    }
}
/// A map of keys alone, which are in order.
fn keys<const W: usize>(
    sink: &mut impl Sink,
    shape: Shape<W>,
    keys: Vec<Key<W>>,
) -> Result<Pin, Error> {
    let mut map = MapBuilder::new(shape);
    for key in keys {
        map.push(sink, key, &[])?;
    }
    map.finish(sink)
}
/// Everything that one index consists of.
struct Objects<'a> {
    store: &'a Store<'a>,
    named: HashSet<Pin>,
    order: Vec<Pin>,
}
impl<'a> Objects<'a> {
    fn new(store: &'a Store<'a>, root: Pin) -> Self {
        Self {
            store,
            named: HashSet::from([root]),
            order: vec![root],
        }
    }
    fn add<const W: usize>(&mut self, shape: Shape<W>, map: &Pin) -> Result<(), Error> {
        let (named, order) = (&mut self.named, &mut self.order);
        tree::reach(self.store, shape, map, &mut HashSet::new(), |pin| {
            if named.insert(pin) {
                order.push(pin);
            }
        })
    }
    fn seal(self) -> Result<Segment, Error> {
        let mut bytes = vec![];
        let packed = self.store.pack(&self.order, &mut bytes);
        let pin = packed.map_err(|failure| match failure {
            Failure::Graph(error) => error,
            _ => unreachable!("memory accepts every write"),
        })?;
        Ok(Segment::from_parts(pin, bytes))
    }
}
/// Which index a root belongs to. Its first detail byte.
#[derive(Clone, Copy)]
#[repr(u8)]
enum Of {
    Declared = b'D',
    Order = b'O',
}
/// What an index describes, and where its maps begin.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Root<const N: usize> {
    of: u8,
    /// The state of the graph.
    state: Pin,
    /// The version of the operations.
    version: Pin,
    /// The longest delay, or a height that none was ever above.
    most: u64,
    maps: [Pin; N],
}
impl<const N: usize> Root<N> {
    fn new(of: Of, state: Pin, version: Pin, most: u64, maps: [Pin; N]) -> Self {
        Self {
            of: of as u8,
            state,
            version,
            most,
            maps,
        }
    }
    fn encode(&self) -> Vec<u8> {
        let mut w = Writer::detailed(Kind::Index, [self.of, 0, 0]);
        w.raw(&self.state);
        w.raw(&self.version);
        w.u64(self.most);
        self.maps.iter().for_each(|map| w.raw(map));
        w.finish()
    }
    fn load(store: &impl Stored, pin: &Pin, of: Of) -> Result<Self, Error> {
        let (detail, mut r) = Bytes::detailed(store.get(pin)?, Kind::Index)?;
        if detail != [of as u8, 0, 0] {
            return Err(Error::Invalid);
        }
        let mut root = Self::new(of, r.pin()?, r.pin()?, r.u64()?, [Pin::default(); N]);
        for map in &mut root.maps {
            *map = r.pin()?;
        }
        r.finish()?;
        Ok(root)
    }
    /// Refuse to describe anything else than this.
    fn expect(&self, state: Pin, version: Pin) -> Result<(), Error> {
        ((self.state, self.version) == (state, version))
            .then_some(())
            .ok_or(Error::Stale)
    }
}
