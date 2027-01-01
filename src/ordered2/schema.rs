//! How a graph is laid out over canonical maps.
use super::{
    store::Objects,
    tree::{Key, Shape},
    wire::{Kind, Reader, Writer},
};
use crate::{Error, Id, Pin};
use std::ops::{Index, IndexMut};

/// The four maps of a graph. Forward rows and declarations are authoritative.
/// The other two are derived from them and can always be rebuilt.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Map {
    /// Occurrence ID to declaration.
    Nodes,
    /// Owner and slot to directed use.
    Forward,
    /// Target, owner and edge ID to nothing. Derived.
    Reverse,
    /// Edge ID to owner. Derived.
    Edges,
}
impl Map {
    /// Storage order of the roots.
    pub const ALL: [Map; 4] = [Map::Nodes, Map::Forward, Map::Reverse, Map::Edges];

    pub const fn shape(self) -> Shape {
        let (tag, width) = match self {
            Map::Nodes => (b'N', 1),
            Map::Forward => (b'F', 2),
            Map::Reverse => (b'R', 3),
            Map::Edges => (b'E', 1),
        };
        Shape { tag, width }
    }
}
/// An index that follows from the rows of a graph.
///
/// Every commit names both, so a graph has the same identity with and without them. A
/// repository with dense packs can leave either out and build it again.
#[cfg_attr(not(feature = "dense"), allow(dead_code))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Derived {
    /// Who uses an occurrence. [`Graph::incoming`](super::Graph::incoming) needs it, and
    /// every edit that adds or removes a use or an occurrence.
    Incoming,
    /// Which occurrence has a use. [`Graph::edge`](super::Graph::edge) needs it, and every
    /// edit of a use.
    Owners,
}
#[cfg_attr(not(feature = "dense"), allow(dead_code))]
impl Derived {
    /// Both of them.
    pub const ALL: [Self; 2] = [Self::Incoming, Self::Owners];

    pub(crate) const fn map(self) -> Map {
        match self {
            Self::Incoming => Map::Reverse,
            Self::Owners => Map::Edges,
        }
    }
}
pub(crate) const START: Key = [0; 3];
pub(crate) fn node_key(id: Id) -> Key {
    [id, 0, 0]
}
pub(crate) fn slot_key(owner: Id, slot: usize) -> Key {
    [owner, slot as u64, 0]
}
pub(crate) fn use_key(target: Id, owner: Id, edge: Id) -> Key {
    [target, owner, edge]
}
pub(crate) fn edge_key(id: Id) -> Key {
    [id, 0, 0]
}

/// One root per map.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Roots([Pin; Map::ALL.len()]);
impl Roots {
    pub fn try_from_fn(mut root: impl FnMut(Map) -> Result<Pin, Error>) -> Result<Self, Error> {
        let mut out = Self([Pin::default(); Map::ALL.len()]);
        for map in Map::ALL {
            out[map] = root(map)?;
        }
        Ok(out)
    }
    pub fn encode(&self) -> Vec<u8> {
        let mut w = Writer::object(Kind::State);
        self.0.iter().for_each(|root| w.raw(root));
        w.finish()
    }
    pub fn load(store: &impl Objects, state: &Pin) -> Result<Self, Error> {
        Self::decode(store.get(state)?)
    }
    pub fn decode(bytes: &[u8]) -> Result<Self, Error> {
        let mut r = Reader::object(bytes, Kind::State)?;
        let roots = Self::try_from_fn(|_| r.pin())?;
        r.finish()?;
        Ok(roots)
    }
}
impl Index<Map> for Roots {
    type Output = Pin;
    fn index(&self, map: Map) -> &Pin {
        &self.0[map as usize]
    }
}
impl IndexMut<Map> for Roots {
    fn index_mut(&mut self, map: Map) -> &mut Pin {
        &mut self.0[map as usize]
    }
}
