//! Which results a change can affect.
use super::{
    meter::Meter,
    revisions::{Graphs, Revisions},
    rows::{Known, Readers, Rows, Said},
    Operations, Place, Refusal,
};
use crate::{
    ordered2::{diff_within, Graph, Lookups, Maps, Store},
    Id, Pin,
};
use std::{
    collections::{btree_map::Entry, BTreeMap, BTreeSet, VecDeque},
    ops::Range,
};

/// Occurrences that two graphs declare differently.
#[derive(Default)]
pub(super) struct Difference {
    /// Present in the second graph, with a new declaration or row.
    pub changed: BTreeSet<Id>,
    /// Those whose own declaration differs, or that only one graph has.
    pub rewritten: BTreeSet<Id>,
    /// Absent from the second graph.
    pub removed: BTreeSet<Id>,
}
pub(super) fn between<E>(
    meter: &Meter,
    before: &Graph<'_>,
    after: &Graph<'_>,
) -> Result<Difference, Refusal<E>> {
    let mut difference = Difference::default();
    if before.commit() == after.commit() {
        return Ok(difference);
    }
    let (mut changed, mut removed) = (BTreeSet::new(), BTreeSet::new());
    let changes = diff_within(before, after, |uses| meter.read(uses))?;
    for change in &changes.nodes {
        match change.after {
            Some(_) => changed.insert(change.id),
            None => removed.insert(change.id),
        };
    }
    for change in &changes.edges {
        changed.extend(change.before.iter().chain(&change.after).map(|u| u.owner));
    }
    difference.changed = &changed - &removed;
    difference.removed = removed;
    difference.rewritten = changes.nodes.iter().map(|change| change.id).collect();
    Ok(difference)
}
/// Every occurrence of a graph, placed at a tick. Asks before each whether to
/// go on, since this alone can take much memory.
pub(super) fn everything<E>(
    meter: &Meter,
    graph: &Graph<'_>,
    tick: u64,
) -> Result<BTreeSet<Place>, Refusal<E>> {
    let mut places = BTreeSet::new();
    graph.visit_nodes(|node| {
        meter.proceed()?;
        places.insert((tick, node.id));
        Ok::<_, Refusal<E>>(())
    })?;
    Ok(places)
}
/// Every place downstream of the seeds, the seeds included. Candidate uses
/// count whether or not they were read, since a change can make them eligible.
///
/// No use may read further back than the longest delay. Nothing is followed
/// beyond a place that is known, and it is not returned, unless it is a seed.
///
/// Takes the number of ticks and that delay together.
pub(super) fn downstream<O: Operations>(
    (ops, meter): (&O, &Meter),
    graphs: &Graphs<'_, '_>,
    rows: &mut Rows,
    seeds: BTreeSet<Place>,
    (ticks, longest): (u64, u64),
    is_known: impl Fn(Place) -> bool,
) -> Result<BTreeSet<Place>, Refusal<O::Error>> {
    let Some((first, _)) = seeds.first() else {
        return Ok(seeds);
    };
    let mut spans = Spans::from(*first);
    let mut todo = seeds.clone();
    let mut reached = seeds;
    // From tick to tick, so that what was read of a graph can go once it is behind.
    while !todo.is_empty() {
        let open = graphs.shared();
        let store = open.graph().store();
        let aside = store.aside();
        let is_full = || aside.as_ref().is_some_and(Store::is_full);
        let mut opened: BTreeMap<Pin, Lookups<'_>> = BTreeMap::new();
        while !is_full() {
            let Some((tick, id)) = todo.pop_first() else {
                break;
            };
            // A use belongs to the graph of the tick that reads it.
            let end = tick.saturating_add(longest).saturating_add(1).min(ticks);
            for span in spans.covering(graphs.revisions, tick..end) {
                if span.pin == open.graph().commit() {
                    span.listed.find(ops, meter, open, rows, id)?;
                } else {
                    let graph = match opened.entry(span.pin) {
                        Entry::Occupied(entry) => entry.into_mut(),
                        Entry::Vacant(entry) => {
                            let graph = Graph::named(aside.as_ref().unwrap_or(store), span.pin)?;
                            entry.insert(Lookups::new(graph))
                        }
                    };
                    span.listed.find(ops, meter, graph, rows, id)?;
                }
                for reader in span.listed.of(rows, span.pin, id) {
                    let place = (tick.saturating_add(reader.delay), reader.id);
                    if span.ticks.contains(&place.0) && !is_known(place) && reached.insert(place) {
                        todo.insert(place);
                    }
                }
            }
            if opened.len() > 2 * spans.listed.len() {
                opened.retain(|pin, _| spans.listed.iter().any(|span| span.pin == *pin));
            }
        }
    }
    Ok(reached)
}
/// Successive ticks that run on the same commit.
struct Span {
    ticks: Range<u64>,
    pin: Pin,
    listed: Listed,
}
/// Spans from one tick on, listed only as far as a change turns out to reach.
struct Spans {
    listed: VecDeque<Span>,
    next: u64,
}
impl Spans {
    fn from(tick: u64) -> Self {
        Self {
            listed: VecDeque::new(),
            next: tick,
        }
    }
    /// Those with some of these ticks. Nobody asks for an earlier one afterwards.
    fn covering(
        &mut self,
        revisions: &Revisions,
        ticks: Range<u64>,
    ) -> impl Iterator<Item = &mut Span> {
        while self.next < ticks.end {
            let Some(pin) = revisions.at(self.next) else {
                break;
            };
            let end = self.next + 1;
            match self.listed.back_mut().filter(|s| s.pin == pin) {
                Some(span) => span.ticks.end = end,
                None => self.listed.push_back(Span {
                    ticks: self.next..end,
                    pin,
                    listed: Listed::default(),
                }),
            }
            self.next = end;
        }
        while self
            .listed
            .front()
            .is_some_and(|s| s.ticks.end <= ticks.start)
        {
            self.listed.pop_front();
        }
        self.listed
            .iter_mut()
            .take_while(move |s| s.ticks.start < ticks.end)
    }
}
/// Someone who reads an occurrence in one way.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct Reader {
    pub id: Id,
    pub delay: u64,
    /// Whether that use depends on history.
    pub is_told: bool,
}
/// Readers of occurrences, found as they are asked for. Each row is read
/// once however many of its targets are asked about.
#[derive(Default)]
pub(super) struct Listed {
    /// Rows that were charged for, each with its length if its uses are below.
    /// The others were kept, and so were all readers of what was asked about.
    rows: BTreeMap<Id, Option<usize>>,
    asked: BTreeSet<Id>,
    by_target: BTreeMap<Id, BTreeSet<Reader>>,
}
impl Listed {
    /// Find who reads an occurrence. What was kept is charged like what is read.
    pub fn find<O: Operations>(
        &mut self,
        ops: &O,
        meter: &Meter,
        graph: &Lookups<'_>,
        rows: &mut Rows,
        id: Id,
    ) -> Result<(), Refusal<O::Error>> {
        if !self.asked.insert(id) {
            return Ok(());
        }
        let commit = graph.graph().commit();
        if let Some(readers) = rows.readers(commit, id) {
            meter.read(readers.uses)?;
            for (owner, uses) in &readers.owners {
                if let Entry::Vacant(entry) = self.rows.entry(*owner) {
                    entry.insert(None);
                    meter.read(*uses)?;
                }
            }
            return Ok(());
        }
        if !graph.has_node(id)? {
            return Ok(());
        }
        let readers = graph.consumers(id)?;
        meter.read(readers.len())?;
        let keeps = rows.keeps(commit);
        if keeps && rows.get(commit, id).is_none() {
            // If it cannot be read, whoever needs it will say so.
            if let Ok(node) = graph.node(id) {
                rows.keep(&node, None);
            }
        }
        let mut owners: Vec<(Id, usize)> = vec![];
        for reader in &readers {
            let owner = reader.owner;
            let known = self.rows.get(&owner).copied();
            let uses = match known.flatten() {
                Some(uses) => uses,
                None => match self.know(meter, rows, (commit, id), (owner, known.is_some()))? {
                    Some(uses) => uses,
                    None => self.read(ops, meter, graph, rows, (owner, known.is_some()))?,
                },
            };
            if keeps && owners.last().is_none_or(|(last, _)| *last != owner) {
                owners.push((owner, uses));
            }
        }
        if keeps {
            let ways = self.by_target.get(&id).into_iter().flatten().copied();
            let readers = Readers {
                uses: readers.len(),
                owners: owners.into(),
                ways: ways.collect(),
            };
            rows.keep_readers(id, readers);
        }
        Ok(())
    }
    /// Find how a row that was kept reads one occurrence, and charge for all of
    /// it if that was not done. Returns its length, or None if it was not kept.
    fn know<E>(
        &mut self,
        meter: &Meter,
        rows: &Rows,
        (commit, id): (Pin, Id),
        (owner, is_charged): (Id, bool),
    ) -> Result<Option<usize>, Refusal<E>> {
        let row = rows.get(commit, owner);
        let Some((uses, ways)) = row.and_then(|row| row.reading(id)) else {
            return Ok(None);
        };
        if !is_charged {
            self.rows.insert(owner, None);
            meter.read(uses)?;
            self.by_target.entry(id).or_default().extend(ways);
            return Ok(Some(uses));
        }
        // Asked about more than once: looking through it for each of its targets
        // would take the square of its length.
        for (target, said) in row.and_then(Known::told).into_iter().flatten() {
            let by_target = self.by_target.entry(target).or_default();
            by_target.insert(said.reader(owner));
        }
        self.rows.insert(owner, Some(uses));
        Ok(Some(uses))
    }
    /// Read a row for everyone it reads, and charge for it if that was not done.
    /// Returns its length.
    fn read<O: Operations>(
        &mut self,
        ops: &O,
        meter: &Meter,
        graph: &Lookups<'_>,
        rows: &mut Rows,
        (owner, is_charged): (Id, bool),
    ) -> Result<usize, Refusal<O::Error>> {
        let row = graph.complete_row(owner)?;
        let uses = row.uses().len();
        self.rows.insert(owner, Some(uses));
        if !is_charged {
            meter.read(uses)?;
        }
        let commit = graph.graph().commit();
        let is_kept = |known: &Known| known.uses().is_some();
        let keeps = rows.keeps(commit) && !rows.get(commit, owner).is_some_and(is_kept);
        let mut said = vec![];
        for edge in row.uses() {
            let asked = Said::of(ops, graph, edge)?;
            let by_target = self.by_target.entry(edge.target).or_default();
            by_target.insert(asked.reader(owner));
            if keeps {
                said.push((*edge, asked));
            }
        }
        if keeps {
            if let Ok(node) = graph.node(owner) {
                rows.keep(&node, Some(&said));
            }
        }
        Ok(uses)
    }
    /// Those who read an occurrence that was asked about, in order.
    pub fn of<'l>(
        &'l self,
        rows: &'l Rows,
        commit: Pin,
        id: Id,
    ) -> impl Iterator<Item = Reader> + 'l {
        let kept = rows.readers(commit, id).map(|readers| readers.ways.iter());
        let read = match kept {
            Some(_) => None,
            None => self.by_target.get(&id).map(BTreeSet::iter),
        };
        let kept = kept.into_iter().flatten();
        kept.chain(read.into_iter().flatten()).copied()
    }
}
