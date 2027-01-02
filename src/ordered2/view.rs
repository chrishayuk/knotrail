//! Pinned, borrowed reads.
use super::{
    edge::{Incoming, Outgoing},
    header::Header,
    record::Record,
    schema::{edge_key, node_key, slot_key, use_key, Map, Roots, START},
    store::Store,
    tree::{self, Key, Opened},
    wire::Reader,
};
use crate::{Error, Hex, Id, Pin, ScoredRow};
use std::fmt;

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
    #[cfg(feature = "compute")]
    pub(crate) fn into_uses(self) -> Vec<Outgoing<'a>> {
        self.0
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
/// Reads of one graph, the same however its maps are looked up.
pub(crate) trait Maps<'a> {
    fn find(&self, map: Map, key: &Key) -> Result<Option<&'a [u8]>, Error>;
    /// Visit entries from a key in order until the callback returns false.
    fn walk(
        &self,
        map: Map,
        from: &Key,
        each: impl FnMut(Key, &'a [u8]) -> Result<bool, Error>,
    ) -> Result<(), Error>;

    fn has_node(&self, id: Id) -> Result<bool, Error> {
        Ok(self.find(Map::Nodes, &node_key(id))?.is_some())
    }
    fn node(&self, id: Id) -> Result<Occurrence<'a>, Error> {
        self.node_if_there(id)?.ok_or(Error::Missing)
    }
    fn node_if_there(&self, id: Id) -> Result<Option<Occurrence<'a>>, Error> {
        let key = node_key(id);
        let found = self.find(Map::Nodes, &key)?;
        found
            .map(|bytes| Occurrence::decode(key, bytes))
            .transpose()
    }
    /// Stored uses of an owner that may not exist.
    fn uses_of(&self, owner: Id) -> Result<Vec<Outgoing<'a>>, Error> {
        let mut row = Collect::new(owner);
        self.walk(Map::Forward, &row.start(), |key, bytes| {
            row.push(key, bytes)
        })?;
        Ok(row.uses)
    }
    fn complete_row(&self, id: Id) -> Result<Row<'a>, Error> {
        Row::complete(self.uses_of(id)?, || self.has_node(id))
    }
    /// Visit consumers until the callback returns false.
    fn walk_incoming(&self, id: Id, mut each: impl FnMut(Incoming) -> bool) -> Result<(), Error> {
        self.walk(
            Map::Reverse,
            &use_key(id, 0, 0),
            |[target, owner, edge], _| Ok(target == id && each(Incoming { owner, edge })),
        )
    }
    fn consumers(&self, id: Id) -> Result<Vec<Incoming>, Error> {
        self.has_node(id)?.then_some(()).ok_or(Error::Missing)?;
        let mut out = vec![];
        self.walk_incoming(id, |i| {
            out.push(i);
            true
        })?;
        Ok(out)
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
impl<'a> Maps<'a> for Graph<'a> {
    fn find(&self, map: Map, key: &Key) -> Result<Option<&'a [u8]>, Error> {
        let found = tree::get(self.store, map.shape(), &self.roots[map], key);
        self.store.explain(map, found)
    }
    fn walk(
        &self,
        map: Map,
        from: &Key,
        each: impl FnMut(Key, &'a [u8]) -> Result<bool, Error>,
    ) -> Result<(), Error> {
        let done = tree::scan(self.store, map.shape(), &self.roots[map], from, each);
        self.store.explain(map, done)
    }
}
/// Which version it is. Read the content with its methods.
impl fmt::Debug for Graph<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Graph")
            .field("commit", &Hex(&self.commit))
            .field("state", &Hex(&self.state))
            .finish_non_exhaustive()
    }
}
impl<'a> Graph<'a> {
    /// Open a commit. Cost does not depend on graph size. Object digests are
    /// checked according to the segment policy. Use [`super::audit`] to
    /// establish that indexes and references are complete.
    pub fn open(store: &'a Store<'a>, commit: Pin) -> Result<Self, Error> {
        Self::with(store, commit, Header::asked(store, &commit)?)
    }
    /// The same for a commit that a session names. If it is not in the store, that lacks
    /// a part of the session, and nobody asked for something that is not there.
    pub(crate) fn named(store: &'a Store<'a>, commit: Pin) -> Result<Self, Error> {
        Self::with(store, commit, Header::load(store, &commit)?)
    }
    /// The same for a commit that a caller gave, and that something else can name as well.
    #[cfg(feature = "compute")]
    pub(crate) fn given(store: &'a Store<'a>, commit: Pin, is_named: bool) -> Result<Self, Error> {
        match is_named {
            true => Self::named(store, commit),
            false => Self::open(store, commit),
        }
    }
    /// Whether the store has a commit whole enough to open it. False only if it is lost
    /// or damaged. An error if that is not known, for example because it could not be
    /// read just then.
    #[cfg(feature = "compute")]
    pub(crate) fn is_there(store: &Store<'_>, commit: Pin) -> Result<bool, Error> {
        match Graph::named(store, commit) {
            Ok(_) => Ok(true),
            Err(Error::Missing | Error::Incomplete | Error::Damaged | Error::Invalid) => Ok(false),
            Err(unknown) => Err(unknown),
        }
    }
    fn with(store: &'a Store<'a>, commit: Pin, header: Header) -> Result<Self, Error> {
        let state = header.state;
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
        self.find(map, key)
    }
    pub(crate) fn scan(
        &self,
        map: Map,
        from: &Key,
        each: impl FnMut(Key, &'a [u8]) -> Result<bool, Error>,
    ) -> Result<(), Error> {
        self.walk(map, from, each)
    }
    /// Count occurrences and uses.
    pub fn counts(&self) -> Result<(u64, u64), Error> {
        let count = |map: Map| tree::count(self.store, map.shape(), &self.roots[map]);
        Ok((count(Map::Nodes)?, count(Map::Forward)?))
    }
    pub(crate) fn contains(&self, id: Id) -> Result<bool, Error> {
        self.has_node(id)
    }
    /// One declaration by stable ID, or None if this graph has no such occurrence. An
    /// error says nothing about whether it has.
    pub fn occurrence(&self, id: Id) -> Result<Option<Occurrence<'a>>, Error> {
        self.node_if_there(id)
    }
    /// One declaration by stable ID, which has to be there.
    pub fn get(&self, id: Id) -> Result<Occurrence<'a>, Error> {
        self.node(id)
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
    /// Visit declarations in ascending ID order without listing them first. An
    /// error of the callback ends it.
    #[cfg(any(feature = "compute", feature = "query"))]
    pub(crate) fn visit_nodes<E: From<Error>>(
        &self,
        mut each: impl FnMut(Occurrence<'a>) -> Result<(), E>,
    ) -> Result<(), E> {
        let mut outcome = Ok(());
        self.scan(Map::Nodes, &START, |key, bytes| {
            outcome = each(Occurrence::decode(key, bytes)?);
            Ok(outcome.is_ok())
        })?;
        outcome
    }
    /// Visit every occurrence with its row, in ascending ID order. This reads both
    /// maps side by side, where a [`Graph::row`] for each would find its way from
    /// the root every time. An error of the callback ends it.
    #[cfg(feature = "compute")]
    pub(crate) fn visit_rows<E: From<Error>>(
        &self,
        mut each: impl FnMut(Occurrence<'a>, Row<'a>) -> Result<(), E>,
    ) -> Result<(), E> {
        let map = Map::Forward;
        let mut uses = tree::Entries::new(self.store, map.shape(), &self.roots[map], &START)?;
        let mut next = uses.next()?;
        self.visit_nodes(|node| {
            let mut row = Collect::new(node.id);
            while let Some((key, bytes)) = next.filter(|([owner, ..], _)| *owner <= node.id) {
                // What an owner that does not exist has is in no row.
                if key[0] == node.id {
                    row.push(key, bytes)?;
                }
                next = uses.next()?;
            }
            each(node, Row(row.uses))
        })
    }
    /// Stored uses of an owner that may not exist.
    pub(crate) fn uses(&self, owner: Id) -> Result<Vec<Outgoing<'a>>, Error> {
        self.uses_of(owner)
    }
    /// Prepare for many row reads. What a read opens stays resident for the
    /// next one.
    pub fn rows(&self) -> Result<Rows<'a>, Error> {
        Ok(Rows(Lookups::new(*self)))
    }
    /// All uses of an existing occurrence in slot order. A present empty row
    /// differs from an unknown occurrence.
    pub fn row(&self, id: Id) -> Result<Row<'a>, Error> {
        self.complete_row(id)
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
        self.consumers(id)
    }
    /// Visit consumers until the callback returns false.
    pub(crate) fn scan_incoming(
        &self,
        id: Id,
        each: impl FnMut(Incoming) -> bool,
    ) -> Result<(), Error> {
        self.walk_incoming(id, each)
    }
}
/// Repeated reads of one pinned graph. Results equal those of [`Graph`].
///
/// Making this reads nothing. It keeps the chunks that reads open, so many
/// reads near each other cost little and a single one costs what it always did.
pub(crate) struct Lookups<'a> {
    graph: Graph<'a>,
    maps: [Opened<'a, Store<'a>>; Map::ALL.len()],
}
impl<'a> Lookups<'a> {
    pub fn new(graph: Graph<'a>) -> Self {
        let open = |map: Map| Opened::new(graph.store, map.shape(), graph.roots[map]);
        Self {
            maps: Map::ALL.map(open),
            graph,
        }
    }
    #[cfg(feature = "compute")]
    pub fn graph(&self) -> &Graph<'a> {
        &self.graph
    }
}
impl<'a> Maps<'a> for Lookups<'a> {
    fn find(&self, map: Map, key: &Key) -> Result<Option<&'a [u8]>, Error> {
        let found = self.maps[map as usize].get(key);
        self.graph.store.explain(map, found)
    }
    fn walk(
        &self,
        map: Map,
        from: &Key,
        each: impl FnMut(Key, &'a [u8]) -> Result<bool, Error>,
    ) -> Result<(), Error> {
        let done = self.maps[map as usize].scan(from, each);
        self.graph.store.explain(map, done)
    }
}
/// Repeated row access to one pinned graph. Results equal [`Graph::row`].
pub struct Rows<'a>(Lookups<'a>);
impl<'a> Rows<'a> {
    /// All uses of an existing occurrence in slot order.
    pub fn row(&self, id: Id) -> Result<Row<'a>, Error> {
        self.0.complete_row(id)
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
#[cfg(all(test, feature = "compute"))]
mod tests {
    use super::*;
    use crate::ordered2::{commit, Body, EdgeDecl, Edit};

    /// Over many chunks, with rows that are empty, short and long, also at both
    /// ends.
    #[test]
    fn rows_side_by_side_are_those_of_each_occurrence() {
        const NODES: u64 = 3_000;
        let mut store = Store::new();
        let body = || Body::new("Op", 1, &[]).unwrap();
        let ids = (1..=NODES).map(|n| n * 3);
        let mut edits: Vec<Edit> = ids.clone().map(|id| Edit::PutNode(id, body())).collect();
        let mut edge = 0;
        for id in ids {
            let uses = [0, 1, 0, 4, 2, 40][(id / 3 % 6) as usize];
            let row = (0..uses).map(|slot| {
                edge += 1;
                let target = ((id * 7 + slot) % NODES + 1) * 3;
                EdgeDecl {
                    id: edge,
                    target,
                    port: 0,
                    weight: slot as f64,
                    body: body(),
                }
            });
            let row: Vec<_> = row.collect();
            if !row.is_empty() {
                edits.push(Edit::SetRow(id, row));
            }
        }
        let first = commit(&store, &[], &edits).unwrap();
        let first = first.admit(&mut store).unwrap();
        let graph = Graph::open(&store, first).unwrap();
        let mut seen = vec![];
        let each = |node: Occurrence<'_>, row: Row<'_>| {
            assert_eq!(node, graph.get(node.id)?);
            assert_eq!(row, graph.row(node.id)?);
            seen.push(node.id);
            Ok::<_, Error>(())
        };
        graph.visit_rows(each).unwrap();
        assert!(seen.into_iter().eq((1..=NODES).map(|n| n * 3)));
        // An error of the callback ends it at once.
        let mut visits = 0;
        let ended = graph.visit_rows(|_, _| {
            visits += 1;
            Err(Error::Limit)
        });
        assert_eq!((ended, visits), (Err(Error::Limit), 1));
    }
}
