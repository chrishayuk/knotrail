//! Complete construction of a graph from its authoritative records.
use super::{
    edge::Outgoing,
    record::Record,
    schema::{edge_key, node_key, slot_key, use_key, Map, Roots, START},
    store::Sink,
    tree::{Key, MapBuilder},
};
use crate::{Error, Id, Pin};

/// Target, owner and edge of a use.
pub(crate) type Use = (Id, Id, Id);

/// Build the index of who uses an occurrence.
pub(crate) fn incoming(uses: &mut [Use], sink: &mut impl Sink) -> Result<Pin, Error> {
    uses.sort_unstable();
    let mut reverse = MapBuilder::new(Map::Reverse.shape());
    for (target, owner, edge) in uses {
        reverse.push(sink, use_key(*target, *owner, *edge), &[])?;
    }
    reverse.finish(sink)
}
/// Build the index of which occurrence has a use.
pub(crate) fn owners(uses: &mut [Use], sink: &mut impl Sink) -> Result<Pin, Error> {
    uses.sort_unstable_by_key(|u| u.2);
    let mut edges = MapBuilder::new(Map::Edges.shape());
    for (_, owner, edge) in uses {
        // Keys must ascend strictly, so a repeated edge ID fails here.
        edges.push(sink, edge_key(*edge), &owner.to_le_bytes())?;
    }
    edges.finish(sink)
}

/// Validates declarations and forward rows as they stream past and derives
/// both indexes from them. Only identifiers are held until the end.
pub(crate) struct Assembler {
    nodes: MapBuilder,
    forward: MapBuilder,
    /// Declared occurrences, ascending.
    ids: Vec<Id>,
    /// Occurrences with uses, ascending.
    owners: Vec<Id>,
    uses: Vec<Use>,
    /// The only key that continues the current row.
    next: Key,
}
impl Assembler {
    pub fn new() -> Self {
        Self {
            nodes: MapBuilder::new(Map::Nodes.shape()),
            forward: MapBuilder::new(Map::Forward.shape()),
            ids: vec![],
            owners: vec![],
            uses: vec![],
            next: START,
        }
    }
    /// Add a declaration. Keys must ascend.
    pub fn node(&mut self, sink: &mut impl Sink, key: Key, value: &[u8]) -> Result<(), Error> {
        Record::decode(value)?;
        let [id, ..] = key;
        if key == node_key(0) {
            return Err(Error::Invalid);
        }
        self.ids.push(id);
        self.nodes.push(sink, key, value)
    }
    /// Add a use. Keys must ascend and slots must count from zero.
    pub fn edge(&mut self, sink: &mut impl Sink, key: Key, value: &[u8]) -> Result<(), Error> {
        let u = Outgoing::decode(key, value)?;
        if key == slot_key(u.owner, 0) {
            self.owners.push(u.owner);
        } else if key != self.next {
            return Err(Error::Invalid);
        }
        self.next = slot_key(u.owner, u.slot + 1);
        self.uses.push((u.target, u.owner, u.id));
        self.forward.push(sink, key, value)
    }
    /// Check every reference and build the remaining maps.
    pub fn finish(mut self, sink: &mut impl Sink) -> Result<Roots, Error> {
        // As `incoming` wants them, too.
        self.uses.sort_unstable();
        let targets = self.uses.iter().map(|u| u.0);
        if !covers(&self.ids, self.owners.iter().copied()) || !covers(&self.ids, targets) {
            return Err(Error::Invalid);
        }
        let reverse = incoming(&mut self.uses, sink)?;
        let edges = owners(&mut self.uses, sink)?;
        let nodes = self.nodes.finish(sink)?;
        let forward = self.forward.finish(sink)?;
        Roots::try_from_fn(|map| {
            Ok(match map {
                Map::Nodes => nodes,
                Map::Forward => forward,
                Map::Reverse => reverse,
                Map::Edges => edges,
            })
        })
    }
}
/// Whether every ascending reference names a declared occurrence.
fn covers(ids: &[Id], references: impl Iterator<Item = Id>) -> bool {
    let mut declared = ids.iter().copied().peekable();
    let mut references = references;
    references.all(|r| {
        while declared.next_if(|id| *id < r).is_some() {}
        declared.peek() == Some(&r)
    })
}
