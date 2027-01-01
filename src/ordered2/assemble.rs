//! Complete construction of a graph from its authoritative records.
use super::{
    edge::Outgoing,
    record::Record,
    schema::{edge_key, node_key, slot_key, use_key, Map, Roots, START},
    store::Sink,
    tree::{Key, MapBuilder, Shape},
};
#[cfg(feature = "dense")]
use super::{
    schema::Derived,
    spill::{Sorted, Spill},
};
use crate::{Error, Id, Pin};
use std::marker::PhantomData;

/// Target, owner and edge of a use.
pub(crate) type Use = (Id, Id, Id);

/// Build the index of who uses an occurrence, with an empty builder for that map.
pub(crate) fn incoming(
    uses: &mut [Use],
    mut reverse: MapBuilder,
    sink: &mut impl Sink,
) -> Result<Pin, Error> {
    uses.sort_unstable();
    for (target, owner, edge) in uses {
        reverse.push(sink, use_key(*target, *owner, *edge), &[])?;
    }
    reverse.finish(sink)
}
/// Build the index of which occurrence has a use, with an empty builder for that map.
pub(crate) fn owners(
    uses: &mut [Use],
    mut edges: MapBuilder,
    sink: &mut impl Sink,
) -> Result<Pin, Error> {
    uses.sort_unstable_by_key(|u| u.2);
    for (_, owner, edge) in uses {
        // Keys must ascend strictly, so a repeated edge ID fails here.
        edges.push(sink, edge_key(*edge), &owner.to_le_bytes())?;
    }
    edges.finish(sink)
}

/// What waits for the end: the occurrences that are declared, and all uses.
enum Held<'s, 'm> {
    Memory {
        /// Declared occurrences, ascending.
        ids: Vec<Id>,
        /// Occurrences with uses, ascending, but for those that came right after their
        /// declaration.
        owners: Vec<Id>,
        uses: Vec<Use>,
        none: PhantomData<&'s &'m ()>,
    },
    #[cfg(feature = "dense")]
    File(Sorted<'s, 'm>),
}
/// Validates declarations and forward rows as they stream past and derives
/// both indexes from them. Only identifiers are held until the end.
pub(crate) struct Assembler<'s, 'm> {
    nodes: MapBuilder,
    forward: MapBuilder,
    held: Held<'s, 'm>,
    /// The occurrence that was declared last.
    last: Option<Id>,
    /// The only key that continues the current row.
    next: Key,
}
impl<'s, 'm> Assembler<'s, 'm> {
    pub fn new() -> Self {
        let held = Held::Memory {
            ids: vec![],
            owners: vec![],
            uses: vec![],
            none: PhantomData,
        };
        Self::holding(held, MapBuilder::new)
    }
    /// One that sorts in a file what is too much for memory. Each row has to come right after
    /// its occurrence.
    #[cfg(feature = "dense")]
    pub fn within(spill: &'s mut Spill<'m>) -> Self {
        Self::holding(Held::File(Sorted::new(spill)), MapBuilder::rising)
    }
    fn holding(held: Held<'s, 'm>, map: fn(Shape) -> MapBuilder) -> Self {
        Self {
            nodes: map(Map::Nodes.shape()),
            forward: map(Map::Forward.shape()),
            held,
            last: None,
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
        self.last = Some(id);
        match &mut self.held {
            Held::Memory { ids, .. } => ids.push(id),
            #[cfg(feature = "dense")]
            Held::File(sorted) => sorted.declare(id)?,
        }
        self.nodes.push(sink, key, value)
    }
    /// Add a use. Keys must ascend and slots must count from zero.
    pub fn edge(&mut self, sink: &mut impl Sink, key: Key, value: &[u8]) -> Result<(), Error> {
        let u = Outgoing::decode(key, value)?;
        if key == slot_key(u.owner, 0) {
            if self.last != Some(u.owner) {
                match &mut self.held {
                    Held::Memory { owners, .. } => owners.push(u.owner),
                    #[cfg(feature = "dense")]
                    Held::File(_) => return Err(Error::Invalid),
                }
            }
        } else if key != self.next {
            return Err(Error::Invalid);
        }
        self.next = slot_key(u.owner, u.slot + 1);
        let held = (u.target, u.owner, u.id);
        match &mut self.held {
            Held::Memory { uses, .. } => uses.push(held),
            #[cfg(feature = "dense")]
            Held::File(sorted) => sorted.push(held)?,
        }
        self.forward.push(sink, key, value)
    }
    /// Check every reference and build the remaining maps.
    pub fn finish(self, sink: &mut impl Sink) -> Result<Roots, Error> {
        let (reverse, edges) = match self.held {
            Held::Memory {
                ids,
                owners: rows,
                mut uses,
                ..
            } => {
                // As `incoming` wants them, too.
                uses.sort_unstable();
                let targets = uses.iter().map(|u| u.0);
                if !covers(&ids, rows.iter().copied()) || !covers(&ids, targets) {
                    return Err(Error::Invalid);
                }
                let map = |map: Map| MapBuilder::new(map.shape());
                let reverse = incoming(&mut uses, map(Map::Reverse), sink)?;
                (reverse, owners(&mut uses, map(Map::Edges), sink)?)
            }
            #[cfg(feature = "dense")]
            Held::File(mut sorted) => {
                sorted.check()?;
                (
                    sorted.build(Derived::Incoming, sink)?,
                    sorted.build(Derived::Owners, sink)?,
                )
            }
        };
        roots(self.nodes, self.forward, [reverse, edges], sink)
    }
    /// As [`Self::finish`], if this sorts in a file, with each index built by `index`. That
    /// returns its root, and can put its chunks elsewhere.
    #[cfg(feature = "dense")]
    pub fn finish_apart(
        self,
        sink: &mut impl Sink,
        mut index: impl FnMut(Derived, &mut Sorted<'s, 'm>) -> Result<Pin, Error>,
    ) -> Result<Roots, Error> {
        let Held::File(mut sorted) = self.held else {
            return Err(Error::Invalid);
        };
        sorted.check()?;
        let indexes = [
            index(Derived::Incoming, &mut sorted)?,
            index(Derived::Owners, &mut sorted)?,
        ];
        roots(self.nodes, self.forward, indexes, sink)
    }
}
/// Finish the maps of what is declared. Those of the indexes are done.
fn roots(
    nodes: MapBuilder,
    forward: MapBuilder,
    [reverse, edges]: [Pin; 2],
    sink: &mut impl Sink,
) -> Result<Roots, Error> {
    let nodes = nodes.finish(sink)?;
    let forward = forward.finish(sink)?;
    Roots::try_from_fn(|map| {
        Ok(match map {
            Map::Nodes => nodes,
            Map::Forward => forward,
            Map::Reverse => reverse,
            Map::Edges => edges,
        })
    })
}
/// Whether every ascending reference names a declared occurrence.
pub(super) fn covers(ids: &[Id], references: impl Iterator<Item = Id>) -> bool {
    let mut declared = ids.iter().copied().peekable();
    let mut references = references;
    references.all(|r| {
        while declared.next_if(|id| *id < r).is_some() {}
        declared.peek() == Some(&r)
    })
}
