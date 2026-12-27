//! Who reads an earlier tick, who has a topic and who watches one, in one graph.
use super::{
    entry::{
        decode, delay_key, editor_key, encode, entry_key, topic_key, Side, DELAYS, EDITORS_ASKED,
        ENTRIES, LONG, TOPICS,
    },
    Index, Of, Root,
};
use crate::{
    compute::{
        meter::Meter,
        reach::between,
        topics::{AsksEditor, Declared},
        Evolve, Operations, Refusal, Topic,
    },
    ordered2::{
        store::{Digests, Sink, Stage},
        tree::{self, Changes, Key, MapBuilder, Opened},
        Graph, Segment, Store,
    },
    Error, Id, Pin,
};
use std::fmt;

const MAPS: usize = 3;

/// What the operations of one graph declare, by occurrence and by topic. It
/// holds only occurrences that read an earlier tick, have a topic or watch one.
///
/// It depends on nothing but the graph and [`Operations::version`], so
/// following an edit gives the same index as making a new one. Every read costs
/// what it finds.
pub struct DeclaredIndex<'a> {
    store: &'a Store<'a>,
    pin: Pin,
    root: Root<MAPS>,
    entries: Opened<'a, Store<'a>>,
    topics: Opened<'a, Store<'a>, LONG>,
    delays: Opened<'a, Store<'a>>,
}
/// Which graph and version it describes. Read the content with its methods.
impl fmt::Debug for DeclaredIndex<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DeclaredIndex")
            .field("state", &crate::Hex(&self.root.state))
            .field("version", &crate::Hex(&self.root.version))
            .finish_non_exhaustive()
    }
}
impl<'a> DeclaredIndex<'a> {
    /// Ask the consumer about every occurrence of a graph.
    ///
    /// It says nothing about editors. For an [`super::super::Evolution`] use
    /// [`DeclaredIndex::build_evolving`].
    pub fn build<O: Operations>(ops: &O, graph: &Graph<'_>) -> Result<Index, Refusal<O::Error>> {
        Self::build_with(ops, None, graph)
    }
    /// The same, and ask each whether it is an [editor](Evolve::is_editor).
    pub fn build_evolving<O: Evolve>(
        ops: &O,
        graph: &Graph<'_>,
    ) -> Result<Index, Refusal<O::Error>> {
        Self::build_with(ops, Some(O::is_editor), graph)
    }
    fn build_with<O: Operations>(
        ops: &O,
        asks: Option<AsksEditor<O>>,
        graph: &Graph<'_>,
    ) -> Result<Index, Refusal<O::Error>> {
        let mut stage = Stage::new(graph.store());
        let root = make(ops, asks, graph, &mut stage)?;
        Ok(Index::seal(stage, &root))
    }
    /// Open an index of any graph in the same store. This reads its root alone.
    pub fn open(store: &'a Store<'a>, pin: Pin) -> Result<Self, Error> {
        let root = Root::load(store, &pin, Of::Declared)?;
        let [entries, topics, delays] = root.maps;
        Ok(Self {
            store,
            pin,
            root,
            entries: Opened::new(store, ENTRIES, entries),
            topics: Opened::new(store, TOPICS, topics),
            delays: Opened::new(store, DELAYS, delays),
        })
    }
    /// What it was opened by.
    pub fn pin(&self) -> Pin {
        self.pin
    }
    /// The [state](Graph::state) of the graph that it describes.
    pub fn state(&self) -> Pin {
        self.root.state
    }
    /// The version of the operations that it describes.
    pub fn version(&self) -> Pin {
        self.root.version
    }
    /// The longest delay of any use. Zero if no use reads an earlier tick.
    pub fn longest(&self) -> u64 {
        self.root.most
    }
    /// Whether editors were asked for when it was made. If not, it knows none,
    /// which does not mean that there are none.
    pub fn names_editors(&self) -> Result<bool, Error> {
        Ok(self.topics.get(&editor_key(EDITORS_ASKED))?.is_some())
    }
    /// Occurrences that can edit the graph, by ascending ID, or None if
    /// [nobody asked](DeclaredIndex::names_editors).
    pub fn editors(&self) -> Result<Option<Vec<Id>>, Error> {
        let mut ids = self.listed(&editor_key(EDITORS_ASKED))?;
        Ok((ids.first() == Some(&EDITORS_ASKED)).then(|| ids.split_off(1)))
    }
    /// The index of an edited graph, at the cost of what was edited. The graph
    /// before the edits has to be the one that this describes. Refused as
    /// [`Error::Stale`] if this names editors, which only
    /// [`DeclaredIndex::follow_evolving`] can go on doing.
    pub fn follow<O: Operations>(
        &self,
        ops: &O,
        before: &Graph<'_>,
        after: &Graph<'_>,
    ) -> Result<Index, Refusal<O::Error>> {
        self.follow_with(ops, None, before, after)
    }
    /// The same for an index that names editors. Refused as [`Error::Stale`] if
    /// this does not.
    pub fn follow_evolving<O: Evolve>(
        &self,
        ops: &O,
        before: &Graph<'_>,
        after: &Graph<'_>,
    ) -> Result<Index, Refusal<O::Error>> {
        self.follow_with(ops, Some(O::is_editor), before, after)
    }
    fn expect<E>(&self, graph: &Graph<'_>, version: Pin, is_asked: bool) -> Result<(), Refusal<E>> {
        self.root.expect(graph.state(), version)?;
        match self.names_editors()? == is_asked {
            true => Ok(()),
            false => Err(Error::Stale.into()),
        }
    }
    fn follow_with<O: Operations>(
        &self,
        ops: &O,
        asks: Option<AsksEditor<O>>,
        before: &Graph<'_>,
        after: &Graph<'_>,
    ) -> Result<Index, Refusal<O::Error>> {
        self.expect(before, ops.version(), asks.is_some())?;
        let difference = between(&Meter::default(), before, after)?;
        let (mut entries, mut topics, mut delays) =
            (Changes::new(), Changes::new(), Changes::new());
        for id in difference.changed.iter().chain(&difference.removed) {
            let old = self.declared(*id)?;
            let new = match difference.removed.contains(id) {
                true => Declared::default(),
                false => {
                    let row = after.row(*id)?;
                    Declared::with_editor(ops, &after.get(*id)?, row.uses(), asks)
                }
            };
            if old == new {
                continue;
            }
            let is_held = new != Declared::default();
            let entry = is_held.then(|| encode(&new)).transpose()?;
            entries.insert(entry_key(*id), entry);
            for key in topic_keys(*id, &old) {
                topics.insert(key, None);
            }
            for key in topic_keys(*id, &new) {
                // One that was there already is not touched.
                if topics.remove(&key).is_none() {
                    topics.insert(key, Some(vec![]));
                }
            }
            if old.delay != new.delay {
                let (gone, come) = (delay_key(old.delay, *id), delay_key(new.delay, *id));
                delays.extend((old.delay > 0).then_some((gone, None)));
                delays.extend((new.delay > 0).then_some((come, Some(vec![]))));
            }
        }
        let store = after.store();
        let mut stage = Stage::new(store);
        let maps = &self.root.maps;
        let maps = [
            tree::update(&mut stage, store, ENTRIES, &maps[0], entries)?,
            tree::update(&mut stage, store, TOPICS, &maps[1], topics)?,
            tree::update(&mut stage, store, DELAYS, &maps[2], delays)?,
        ];
        // The first reader has the longest delay.
        let mut longest = 0;
        tree::scan(
            &stage,
            DELAYS,
            &maps[2],
            &Key::default(),
            |[left, ..], _| {
                longest = u64::MAX - left;
                Ok(false)
            },
        )?;
        let root = Root::new(
            Of::Declared,
            after.state(),
            self.root.version,
            longest,
            maps,
        );
        Ok(Index::seal(stage, &root))
    }
    /// Occurrences that read an earlier tick, by ascending ID.
    pub fn readers(&self) -> Result<Vec<Id>, Error> {
        let mut ids = vec![];
        self.delays.scan(&Key::default(), |[_, id, _], _| {
            ids.push(id);
            Ok(true)
        })?;
        ids.sort_unstable();
        Ok(ids)
    }
    /// Occurrences that are found under a topic, by ascending ID.
    pub fn under(&self, topic: &Topic) -> Result<Vec<Id>, Error> {
        self.related(topic, Side::Had)
    }
    /// Occurrences that [watch](Operations::watches) a topic, by ascending ID.
    pub fn watchers(&self, topic: &Topic) -> Result<Vec<Id>, Error> {
        self.related(topic, Side::Watched)
    }
    pub(super) fn related(&self, topic: &Topic, side: Side) -> Result<Vec<Id>, Error> {
        self.listed(&topic_key(topic, side, 0))
    }
    /// Everyone whose key begins like this one.
    fn listed(&self, from: &Key<LONG>) -> Result<Vec<Id>, Error> {
        let mut ids = vec![];
        self.topics.scan(from, |key, _| {
            let is_there = key[..LONG - 1] == from[..LONG - 1];
            ids.extend(is_there.then_some(key[LONG - 1]));
            Ok(is_there)
        })?;
        Ok(ids)
    }
    /// What an occurrence declares. Nothing if it is not in the index.
    pub(in crate::compute) fn declared(&self, id: Id) -> Result<Declared, Error> {
        let entry = self.entries.get(&entry_key(id))?;
        entry.map_or(Ok(Declared::default()), decode)
    }
    /// Make the index again and compare. Then read all of it.
    pub fn audit<O: Operations>(
        &self,
        ops: &O,
        graph: &Graph<'_>,
    ) -> Result<(), Refusal<O::Error>> {
        self.audit_with(ops, None, graph)
    }
    /// The same for an index that names editors.
    pub fn audit_evolving<O: Evolve>(
        &self,
        ops: &O,
        graph: &Graph<'_>,
    ) -> Result<(), Refusal<O::Error>> {
        self.audit_with(ops, Some(O::is_editor), graph)
    }
    fn audit_with<O: Operations>(
        &self,
        ops: &O,
        asks: Option<AsksEditor<O>>,
        graph: &Graph<'_>,
    ) -> Result<(), Refusal<O::Error>> {
        self.expect(graph, ops.version(), asks.is_some())?;
        if make(ops, asks, graph, &mut Digests)? != self.root {
            return Err(Error::Invalid.into());
        }
        // Equal roots prove what the bodies are. Reading proves that they are there.
        self.entries.scan(&Key::default(), |_, _| Ok(true))?;
        self.topics.scan(&[0; LONG], |_, _| Ok(true))?;
        self.delays.scan(&Key::default(), |_, _| Ok(true))?;
        Ok(())
    }
    /// Exactly the objects of this index as one segment, for example to keep it
    /// through a compaction.
    pub fn extract(&self) -> Result<Segment, Error> {
        let mut objects = super::Objects::new(self.store, self.pin);
        let [entries, topics, delays] = &self.root.maps;
        objects.add(ENTRIES, entries)?;
        objects.add(TOPICS, topics)?;
        objects.add(DELAYS, delays)?;
        objects.seal()
    }
}
fn topic_keys(id: Id, declared: &Declared) -> impl Iterator<Item = Key<LONG>> + '_ {
    let had = declared.topics.iter();
    let had = had.map(move |topic| topic_key(topic, Side::Had, id));
    let watched = declared.watches.iter();
    let edits = declared.is_editor.then(|| editor_key(id));
    had.chain(watched.map(move |topic| topic_key(topic, Side::Watched, id)))
        .chain(edits)
}
fn make<O: Operations>(
    ops: &O,
    asks: Option<AsksEditor<O>>,
    graph: &Graph<'_>,
    sink: &mut impl Sink,
) -> Result<Root<MAPS>, Refusal<O::Error>> {
    let mut entries = MapBuilder::new(ENTRIES);
    let (mut topics, mut delays) = (vec![], vec![]);
    topics.extend(asks.map(|_| editor_key(EDITORS_ASKED)));
    graph.visit_rows(|node, row| {
        let declared = Declared::with_editor(ops, &node, row.uses(), asks);
        if declared != Declared::default() {
            entries.push(sink, entry_key(node.id), &encode(&declared)?)?;
            topics.extend(topic_keys(node.id, &declared));
            delays.extend((declared.delay > 0).then(|| delay_key(declared.delay, node.id)));
        }
        Ok::<_, Refusal<O::Error>>(())
    })?;
    topics.sort_unstable();
    delays.sort_unstable();
    let longest = delays.first().map_or(0, |[left, ..]| u64::MAX - left);
    let maps = [
        entries.finish(sink)?,
        super::keys(sink, TOPICS, topics)?,
        super::keys(sink, DELAYS, delays)?,
    ];
    Ok(Root::new(
        Of::Declared,
        graph.state(),
        ops.version(),
        longest,
        maps,
    ))
}
