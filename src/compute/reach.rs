//! Which results a change can affect.
use super::{
    meter::Meter,
    revisions::{Graphs, Opened, Revisions},
    Dependence, Operations, Place, Refusal,
};
use crate::{
    ordered2::{diff_within, Graph, Lookups, Maps},
    Id, Pin,
};
use std::{
    collections::{BTreeMap, BTreeSet},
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
pub(super) fn downstream<O: Operations>(
    ops: &O,
    meter: &Meter,
    graphs: &Graphs<'_, '_>,
    seeds: BTreeSet<Place>,
    ticks: u64,
    longest: u64,
    is_known: impl Fn(Place) -> bool,
) -> Result<BTreeSet<Place>, Refusal<O::Error>> {
    let Some((first, _)) = seeds.first() else {
        return Ok(seeds);
    };
    let mut spans = Spans::from(*first);
    let mut todo: Vec<Place> = seeds.iter().copied().collect();
    let mut reached = seeds;
    while let Some((tick, id)) = todo.pop() {
        // A use belongs to the graph of the tick that reads it.
        let end = tick.saturating_add(longest).saturating_add(1).min(ticks);
        for span in spans.covering(graphs.revisions, tick..end) {
            for reader in span.readers.of(ops, meter, graphs, id)? {
                let place = (tick.saturating_add(reader.delay), reader.id);
                if span.ticks.contains(&place.0) && !is_known(place) && reached.insert(place) {
                    todo.push(place);
                }
            }
        }
    }
    Ok(reached)
}
/// Successive ticks that run on the same commit.
struct Span<'r, 'g> {
    ticks: Range<u64>,
    readers: Readers<'r, 'g>,
}
/// Spans from one tick on, listed only as far as a change turns out to reach.
struct Spans<'r, 'g> {
    listed: Vec<Span<'r, 'g>>,
    next: u64,
}
impl<'r, 'g> Spans<'r, 'g> {
    fn from(tick: u64) -> Self {
        Self {
            listed: vec![],
            next: tick,
        }
    }
    fn covering(&mut self, revisions: &Revisions, ticks: Range<u64>) -> &mut [Span<'r, 'g>] {
        while self.next < ticks.end {
            let Some(pin) = revisions.at(self.next) else {
                break;
            };
            let end = self.next + 1;
            match self.listed.last_mut().filter(|s| s.readers.pin == pin) {
                Some(span) => span.ticks.end = end,
                None => self.listed.push(Span {
                    ticks: self.next..end,
                    readers: Readers::new(pin),
                }),
            }
            self.next = end;
        }
        let first = self.listed.partition_point(|s| s.ticks.end <= ticks.start);
        let last = self.listed.partition_point(|s| s.ticks.start < ticks.end);
        &mut self.listed[first..last]
    }
}
struct Readers<'r, 'g> {
    pin: Pin,
    graph: Option<Opened<'r, 'g>>,
    listed: Listed,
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
    rows: BTreeSet<Id>,
    asked: BTreeSet<Id>,
    by_target: BTreeMap<Id, BTreeSet<Reader>>,
}
impl<'r, 'g> Readers<'r, 'g> {
    fn new(pin: Pin) -> Self {
        Self {
            pin,
            graph: None,
            listed: Listed::default(),
        }
    }
    fn of<O: Operations>(
        &mut self,
        ops: &O,
        meter: &Meter,
        graphs: &'r Graphs<'_, 'g>,
        id: Id,
    ) -> Result<&BTreeSet<Reader>, Refusal<O::Error>> {
        let graph = match &self.graph {
            Some(graph) => graph,
            None => self.graph.insert(graphs.open(self.pin)?),
        };
        self.listed.of(ops, meter, graph, id)
    }
}
impl Listed {
    pub fn of<O: Operations>(
        &mut self,
        ops: &O,
        meter: &Meter,
        graph: &Lookups<'_>,
        id: Id,
    ) -> Result<&BTreeSet<Reader>, Refusal<O::Error>> {
        if self.asked.insert(id) && graph.has_node(id)? {
            let readers = graph.consumers(id)?;
            meter.read(readers.len())?;
            for reader in readers {
                if !self.rows.insert(reader.owner) {
                    continue;
                }
                let row = graph.complete_row(reader.owner)?;
                meter.read(row.uses().len())?;
                for edge in row.uses() {
                    let target = graph.node(edge.target)?;
                    let reader = Reader {
                        id: reader.owner,
                        delay: ops.delay(edge),
                        is_told: ops.dependence(edge, &target) == Dependence::History,
                    };
                    self.by_target
                        .entry(edge.target)
                        .or_default()
                        .insert(reader);
                }
            }
        }
        Ok(self.by_target.entry(id).or_default())
    }
}
