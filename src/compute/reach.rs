//! Which results a change can affect.
use super::{revisions::Graphs, Operations, Place};
use crate::{
    ordered2::{diff, Graph},
    snapshot::{Error, Id, Pin},
};
use std::collections::{BTreeMap, BTreeSet};

/// Occurrences that two graphs declare differently.
pub(super) struct Difference {
    /// Present in the second graph, with a new declaration or row.
    pub changed: BTreeSet<Id>,
    /// Absent from the second graph.
    pub removed: BTreeSet<Id>,
}
pub(super) fn between(before: &Graph<'_>, after: &Graph<'_>) -> Result<Difference, Error> {
    let (mut changed, mut removed) = (BTreeSet::new(), BTreeSet::new());
    if before.commit() == after.commit() {
        return Ok(Difference { changed, removed });
    }
    let changes = diff(before, after)?;
    for change in &changes.nodes {
        match change.after {
            Some(_) => changed.insert(change.id),
            None => removed.insert(change.id),
        };
    }
    for change in &changes.edges {
        changed.extend(change.before.iter().chain(&change.after).map(|u| u.owner));
    }
    let changed = &changed - &removed;
    Ok(Difference { changed, removed })
}
/// Every place downstream of the seeds, the seeds included. Candidate uses
/// count whether or not they were read, since a change can make them eligible.
///
/// No use may read further back than the longest delay.
pub(super) fn downstream<O: Operations>(
    ops: &O,
    graphs: &Graphs<'_, '_>,
    seeds: BTreeSet<Place>,
    ticks: u64,
    longest: u64,
) -> Result<BTreeSet<Place>, Error> {
    let Some((first, _)) = seeds.first() else {
        return Ok(seeds);
    };
    // Most spans are never asked about, so none is opened before it is.
    let spans = graphs.revisions.spans(*first..ticks).into_iter();
    let mut spans: Vec<_> = spans
        .map(|(start, end, pin)| (start, end, Readers::new(pin)))
        .collect();
    let mut todo: Vec<Place> = seeds.iter().copied().collect();
    let mut reached = seeds;
    while let Some((tick, id)) = todo.pop() {
        // A use belongs to the graph of the tick that reads it.
        let first = spans.partition_point(|(_, end, _)| *end <= tick);
        for (start, end, readers) in &mut spans[first..] {
            if *start > tick.saturating_add(longest) {
                break;
            }
            for (reader, delay) in readers.of(ops, graphs, id)? {
                let place = (tick.saturating_add(*delay), *reader);
                if (*start..*end).contains(&place.0) && reached.insert(place) {
                    todo.push(place);
                }
            }
        }
    }
    Ok(reached)
}
/// Readers with their delays, found as they are asked for. Each row is read
/// once however many of its targets are asked about.
struct Readers<'g> {
    pin: Pin,
    graph: Option<Graph<'g>>,
    rows: BTreeSet<Id>,
    asked: BTreeSet<Id>,
    by_target: BTreeMap<Id, BTreeSet<(Id, u64)>>,
}
impl<'g> Readers<'g> {
    fn new(pin: Pin) -> Self {
        Self {
            pin,
            graph: None,
            rows: BTreeSet::new(),
            asked: BTreeSet::new(),
            by_target: BTreeMap::new(),
        }
    }
    fn of<O: Operations>(
        &mut self,
        ops: &O,
        graphs: &Graphs<'_, 'g>,
        id: Id,
    ) -> Result<&BTreeSet<(Id, u64)>, Error> {
        let graph = match self.graph {
            Some(graph) => graph,
            None => *self.graph.insert(graphs.open(self.pin)?),
        };
        if self.asked.insert(id) && graph.contains(id)? {
            for reader in graph.incoming(id)? {
                if !self.rows.insert(reader.owner) {
                    continue;
                }
                for edge in graph.row(reader.owner)?.uses() {
                    let reader = (reader.owner, ops.delay(edge));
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
