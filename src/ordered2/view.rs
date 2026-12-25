//! Pinned, borrowed reads.
use super::{
    edge::{Incoming, Outgoing},
    header::Header,
    record::Record,
    schema::{edge_key, node_key, slot_key, use_key, Map, Roots, START},
    store::Store,
    tree::{self, Fence, Key},
    wire::Reader,
};
use crate::{
    snapshot::{Error, Id, Pin},
    ScoredRow,
};

/// One occurrence in a pinned graph.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Occurrence<'a> {
    /// Stable identity.
    pub id: Id,
    /// Label, origin and typed properties.
    pub record: Record<'a>,
}
impl<'a> Occurrence<'a> {
    pub(crate) fn decode([id, ..]: Key, bytes: &'a [u8]) -> Result<Self, Error> {
        let record = Record::decode(bytes)?;
        Ok(Self { id, record })
    }
}
/// A complete ordered row. Labels and properties borrow the store.
#[derive(Clone, Debug, PartialEq)]
pub struct Row<'a>(Vec<Outgoing<'a>>);
impl<'a> Row<'a> {
    /// An audited graph has no use without an owner. Only an empty row needs
    /// the declaration to tell present from unknown.
    fn complete(
        uses: Vec<Outgoing<'a>>,
        is_present: impl FnOnce() -> Result<bool, Error>,
    ) -> Result<Self, Error> {
        match !uses.is_empty() || is_present()? {
            true => Ok(Self(uses)),
            false => Err(Error::Missing),
        }
    }
    /// Uses in slot order, including repeated identical connections.
    pub fn uses(&self) -> &[Outgoing<'a>] {
        &self.0
    }
}
impl<'s> ScoredRow<Outgoing<'s>> for Row<'s> {
    fn scored<'a>(&'a self) -> impl Iterator<Item = (Outgoing<'s>, f64)> + 'a
    where
        Outgoing<'s>: 'a,
    {
        self.0.iter().map(|u| (*u, u.weight))
    }
}
/// A pinned, borrowed view of one commit.
#[derive(Clone, Copy)]
pub struct Graph<'a> {
    store: &'a Store<'a>,
    commit: Pin,
    state: Pin,
    roots: Roots,
}
impl<'a> Graph<'a> {
    /// Open a commit. Cost does not depend on graph size. Object digests are
    /// checked according to the segment policy. Use [`super::audit`] to
    /// establish that indexes and references are complete.
    pub fn open(store: &'a Store<'a>, commit: Pin) -> Result<Self, Error> {
        let state = Header::load(store, &commit)?.state;
        Ok(Self {
            store,
            commit,
            state,
            roots: Roots::load(store, &state)?,
        })
    }
    /// Publication identity. Pair it with every retained reference.
    pub fn commit(&self) -> Pin {
        self.commit
    }
    /// Content identity of the graph. Independent of history. Equality is
    /// not permission to reuse a result obtained under another commit.
    pub fn state(&self) -> Pin {
        self.state
    }
    /// Ordered parents of this commit.
    pub fn parents(&self) -> Result<Vec<Pin>, Error> {
        Ok(Header::load(self.store, &self.commit)?.parents)
    }
    pub(crate) fn store(&self) -> &'a Store<'a> {
        self.store
    }
    pub(crate) fn roots(&self) -> &Roots {
        &self.roots
    }
    pub(crate) fn lookup(&self, map: Map, key: &Key) -> Result<Option<&'a [u8]>, Error> {
        tree::get(self.store, map.shape(), &self.roots[map], key)
    }
    pub(crate) fn scan(
        &self,
        map: Map,
        from: &Key,
        each: impl FnMut(Key, &'a [u8]) -> Result<bool, Error>,
    ) -> Result<(), Error> {
        tree::scan(self.store, map.shape(), &self.roots[map], from, each)
    }
    /// Count occurrences and uses.
    pub fn counts(&self) -> Result<(u64, u64), Error> {
        let count = |map: Map| tree::count(self.store, map.shape(), &self.roots[map]);
        Ok((count(Map::Nodes)?, count(Map::Forward)?))
    }
    pub(crate) fn contains(&self, id: Id) -> Result<bool, Error> {
        Ok(self.lookup(Map::Nodes, &node_key(id))?.is_some())
    }
    fn require(&self, id: Id) -> Result<(), Error> {
        self.contains(id)?.then_some(()).ok_or(Error::Missing)
    }
    /// One declaration by stable ID.
    pub fn get(&self, id: Id) -> Result<Occurrence<'a>, Error> {
        let key = node_key(id);
        let bytes = self.lookup(Map::Nodes, &key)?.ok_or(Error::Missing)?;
        Occurrence::decode(key, bytes)
    }
    /// Declarations in ascending ID order.
    pub fn nodes(&self) -> Result<Vec<Occurrence<'a>>, Error> {
        let mut out = vec![];
        self.scan(Map::Nodes, &START, |key, bytes| {
            out.push(Occurrence::decode(key, bytes)?);
            Ok(true)
        })?;
        Ok(out)
    }
    /// Stored uses of an owner that may not exist.
    pub(crate) fn uses(&self, owner: Id) -> Result<Vec<Outgoing<'a>>, Error> {
        let mut row = Collect::new(owner);
        self.scan(Map::Forward, &row.start(), |key, bytes| {
            row.push(key, bytes)
        })?;
        Ok(row.uses)
    }
    /// Prepare for many row reads. This reads the upper parts of two maps,
    /// about a thousandth of their entries, and keeps them resident.
    pub fn rows(&self) -> Result<Rows<'a>, Error> {
        let fence = |map: Map| Fence::open(self.store, map.shape(), &self.roots[map]);
        Ok(Rows {
            store: self.store,
            uses: fence(Map::Forward)?,
            nodes: fence(Map::Nodes)?,
        })
    }
    /// All uses of an existing occurrence in slot order. A present empty row
    /// differs from an unknown occurrence.
    pub fn row(&self, id: Id) -> Result<Row<'a>, Error> {
        Row::complete(self.uses(id)?, || self.contains(id))
    }
    pub(crate) fn owner(&self, edge: Id) -> Result<Option<Id>, Error> {
        self.lookup(Map::Edges, &edge_key(edge))?
            .map(|bytes| Reader::new(bytes).u64())
            .transpose()
    }
    /// One use by stable ID, with its slot at this revision.
    pub fn edge(&self, id: Id) -> Result<Outgoing<'a>, Error> {
        let owner = self.owner(id)?.ok_or(Error::Missing)?;
        let row = self.uses(owner)?;
        row.into_iter().find(|u| u.id == id).ok_or(Error::Invalid)
    }
    /// Consumers in owner and edge ID order. Derived from the forward rows.
    pub fn incoming(&self, id: Id) -> Result<Vec<Incoming>, Error> {
        self.require(id)?;
        let mut out = vec![];
        self.scan_incoming(id, |i| {
            out.push(i);
            true
        })?;
        Ok(out)
    }
    /// Visit consumers until the callback returns false.
    pub(crate) fn scan_incoming(
        &self,
        id: Id,
        mut each: impl FnMut(Incoming) -> bool,
    ) -> Result<(), Error> {
        self.scan(
            Map::Reverse,
            &use_key(id, 0, 0),
            |[target, owner, edge], _| Ok(target == id && each(Incoming { owner, edge })),
        )
    }
}
/// Repeated row access to one pinned graph. Results equal [`Graph::row`].
pub struct Rows<'a> {
    store: &'a Store<'a>,
    uses: Fence<'a>,
    /// Graphs often point at many empty rows, so these are remembered too.
    nodes: Fence<'a>,
}
impl<'a> Rows<'a> {
    /// All uses of an existing occurrence in slot order.
    pub fn row(&self, id: Id) -> Result<Row<'a>, Error> {
        let mut row = Collect::new(id);
        self.uses
            .scan(self.store, &row.start(), |key, bytes| row.push(key, bytes))?;
        Row::complete(row.uses, || self.nodes.contains(self.store, &node_key(id)))
    }
}
/// Gathers one owner's row from an ordered scan.
struct Collect<'a> {
    owner: Id,
    uses: Vec<Outgoing<'a>>,
}
impl<'a> Collect<'a> {
    fn new(owner: Id) -> Self {
        Self {
            owner,
            uses: vec![],
        }
    }
    fn start(&self) -> Key {
        slot_key(self.owner, 0)
    }
    /// Returns false once the scan has left the row.
    fn push(&mut self, key: Key, bytes: &'a [u8]) -> Result<bool, Error> {
        if key[0] != self.owner {
            return Ok(false);
        }
        if key != slot_key(self.owner, self.uses.len()) {
            return Err(Error::Invalid);
        }
        self.uses.push(Outgoing::decode(key, bytes)?);
        Ok(true)
    }
}
