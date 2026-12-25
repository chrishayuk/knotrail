//! Which results a change can affect.
use super::{Operations, Place};
use crate::{
    ordered2::Graph,
    snapshot::{Error, Id},
};
use std::collections::{BTreeMap, BTreeSet};

/// Every place downstream of the seeds, the seeds included. Candidate uses
/// count whether or not they were read, since a change can make them eligible.
pub(super) fn downstream<O: Operations>(
    ops: &O,
    graph: &Graph<'_>,
    seeds: BTreeSet<Place>,
    ticks: u64,
) -> Result<BTreeSet<Place>, Error> {
    let readers = readers(ops, graph, seeds.iter().map(|(_, id)| *id).collect())?;
    let mut todo: Vec<Place> = seeds.iter().copied().collect();
    let mut reached = seeds;
    while let Some((tick, id)) = todo.pop() {
        for (reader, delay) in readers.get(&id).into_iter().flatten() {
            let place = (tick.saturating_add(*delay), *reader);
            if place.0 < ticks && reached.insert(place) {
                todo.push(place);
            }
        }
    }
    Ok(reached)
}
/// Readers with their delays, for every occurrence reachable at any tick.
fn readers<O: Operations>(
    ops: &O,
    graph: &Graph<'_>,
    mut seen: BTreeSet<Id>,
) -> Result<BTreeMap<Id, BTreeSet<(Id, u64)>>, Error> {
    let mut todo: Vec<Id> = seen.iter().copied().collect();
    while let Some(id) = todo.pop() {
        for reader in graph.incoming(id)? {
            if seen.insert(reader.owner) {
                todo.push(reader.owner);
            }
        }
    }
    let mut readers: BTreeMap<Id, BTreeSet<_>> = BTreeMap::new();
    for owner in &seen {
        for edge in graph.row(*owner)?.uses() {
            if seen.contains(&edge.target) {
                let reader = (*owner, ops.delay(edge));
                readers.entry(edge.target).or_default().insert(reader);
            }
        }
    }
    Ok(readers)
}
