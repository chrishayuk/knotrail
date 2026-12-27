//! What a session takes from an index in place of asking the consumer.
use super::{entry::Side, DeclaredIndex};
use crate::{
    compute::{topics::Declared, Operations, Topic},
    ordered2::{Graph, Occurrence, Outgoing},
    Error, Id, Pin,
};
use std::{collections::BTreeSet, sync::OnceLock};

/// The index of the commit that a session opened with.
///
/// An occurrence has the same declaration in every commit of the session until
/// an edit changes it. So one index answers for every tick, except for what is
/// known, which the session holds in memory from then on.
pub(in crate::compute) struct Base {
    pin: Pin,
    state: Pin,
    /// Read from the index or asked for since. The index no longer counts.
    known: BTreeSet<Id>,
    /// Those of them that an edit has changed in some commit.
    edited: BTreeSet<Id>,
}
impl Base {
    /// None if this index is lost, damaged or describes something else.
    pub fn open<O: Operations>(ops: &O, graph: &Graph<'_>, pin: Pin) -> Option<(Self, u64)> {
        let index = DeclaredIndex::open(graph.store(), pin).ok()?;
        let base = Self {
            pin,
            state: graph.state(),
            known: BTreeSet::new(),
            edited: BTreeSet::new(),
        };
        let is_its = index.state() == graph.state() && index.version() == ops.version();
        is_its.then(|| (base, index.longest()))
    }
    pub fn is_known(&self, id: Id) -> bool {
        self.known.contains(&id)
    }
    /// From now on the session answers for this one itself.
    pub fn know(&mut self, id: Id) {
        self.known.insert(id);
    }
    pub fn note_edits<'i>(&mut self, ids: impl IntoIterator<Item = &'i Id>) {
        self.edited.extend(ids);
    }
    /// What the index says about those that are not known yet.
    pub fn learn(
        &self,
        graph: &Graph<'_>,
        ids: impl IntoIterator<Item = Id>,
    ) -> Result<Vec<(Id, Declared)>, Error> {
        let mut unknown = ids.into_iter().filter(|id| !self.is_known(*id)).peekable();
        if unknown.peek().is_none() {
            return Ok(vec![]);
        }
        let index = DeclaredIndex::open(graph.store(), self.pin)?;
        unknown.map(|id| Ok((id, index.declared(id)?))).collect()
    }
    /// Everyone who has or watches a topic, except those who are known.
    pub fn related(
        &self,
        graph: &Graph<'_>,
        topics: &BTreeSet<Topic>,
        side: Side,
    ) -> Result<Vec<Id>, Error> {
        if topics.is_empty() {
            return Ok(vec![]);
        }
        let index = DeclaredIndex::open(graph.store(), self.pin)?;
        let mut ids = vec![];
        for topic in topics {
            ids.extend(index.related(topic, side)?);
        }
        ids.retain(|id| !self.is_known(*id));
        Ok(ids)
    }
}
/// The same for a pass, which reads the index many times and learns nothing.
pub(in crate::compute) struct Reader<'r, 'g> {
    base: &'r Base,
    graph: Graph<'g>,
    index: OnceLock<DeclaredIndex<'g>>,
}
impl<'r, 'g> Reader<'r, 'g> {
    pub fn new(base: &'r Base, graph: Graph<'g>) -> Self {
        Self {
            base,
            graph,
            index: OnceLock::new(),
        }
    }
    fn index(&self) -> Result<&DeclaredIndex<'g>, Error> {
        if let Some(index) = self.index.get() {
            return Ok(index);
        }
        let index = DeclaredIndex::open(self.graph.store(), self.base.pin)?;
        Ok(self.index.get_or_init(|| index))
    }
    /// What an occurrence watches, or None if the session knows that itself.
    pub fn watched_by(&self, id: Id) -> Result<Option<BTreeSet<Topic>>, Error> {
        match self.base.is_known(id) {
            true => Ok(None),
            false => Ok(Some(self.index()?.declared(id)?.watches)),
        }
    }
    /// Everyone found under a topic, except those who are known.
    pub fn under(&self, topic: &Topic) -> Result<Vec<Id>, Error> {
        let mut ids = self.index()?.under(topic)?;
        ids.retain(|id| !self.base.is_known(*id));
        Ok(ids)
    }
    /// Whether the consumer still declares what the index says. After an edit
    /// the index says nothing about an occurrence, except where a tick runs on
    /// the graph that it describes.
    pub fn agrees<O: Operations>(
        &self,
        ops: &O,
        node: &Occurrence<'_>,
        uses: &[Outgoing<'_>],
        state: impl FnOnce() -> Result<Pin, Error>,
    ) -> Result<bool, Error> {
        if self.base.edited.contains(&node.id) && state()? != self.base.state {
            return Ok(true);
        }
        Ok(self.index()?.declared(node.id)? == Declared::of(ops, node, uses))
    }
}
