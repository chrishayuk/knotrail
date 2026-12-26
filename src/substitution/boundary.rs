//! Where a region touches the rest of a graph.
use crate::{
    ordered2::{Graph, Outgoing},
    snapshot::{Error, Id},
};
use std::collections::BTreeSet;

/// A use that crosses the boundary of a region. Read the rest of its
/// declaration through the edge ID. Repeated uses stay apart.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Connection {
    /// Consuming occurrence.
    pub owner: Id,
    /// Position in the owner's row.
    pub slot: usize,
    /// Stable identity of the use.
    pub edge: Id,
    /// Occurrence that is read.
    pub target: Id,
    /// Output port of that occurrence.
    pub port: u32,
}
impl From<&Outgoing<'_>> for Connection {
    fn from(e: &Outgoing<'_>) -> Self {
        Self {
            owner: e.owner,
            slot: e.slot,
            edge: e.id,
            target: e.target,
            port: e.port,
        }
    }
}
/// Every crossing use, by owner and slot. Dependencies that a consumer keeps
/// in its own code are not in here.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Boundary {
    /// The region reads something outside.
    pub inputs: Vec<Connection>,
    /// Something outside reads the region.
    pub outputs: Vec<Connection>,
}
/// A region and its boundary in one version of a graph.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Part {
    /// Occurrences that belong to it.
    pub region: BTreeSet<Id>,
    /// Where it touches the rest.
    pub boundary: Boundary,
}
/// Find the boundary of a region that is not empty.
pub fn boundary(graph: &Graph<'_>, region: &BTreeSet<Id>) -> Result<Boundary, Error> {
    if region.is_empty() {
        return Err(Error::Invalid);
    }
    let mut found = Boundary::default();
    for &id in region {
        let row = graph.row(id)?;
        let inputs = row.uses().iter().filter(|e| !region.contains(&e.target));
        found.inputs.extend(inputs.map(Connection::from));
        for reader in graph.incoming(id)? {
            if !region.contains(&reader.owner) {
                let edge = graph.edge(reader.edge)?;
                found.outputs.push(Connection::from(&edge));
            }
        }
    }
    found.outputs.sort_unstable();
    Ok(found)
}
/// Everything that some occurrences use, down to but without the inputs. This
/// finds the region that computes known results from known inputs.
pub fn between(
    graph: &Graph<'_>,
    results: impl IntoIterator<Item = Id>,
    inputs: &BTreeSet<Id>,
) -> Result<BTreeSet<Id>, Error> {
    let mut todo: Vec<Id> = results.into_iter().collect();
    let mut found = BTreeSet::new();
    while let Some(id) = todo.pop() {
        if inputs.contains(&id) || !found.insert(id) {
            continue;
        }
        todo.extend(graph.row(id)?.uses().iter().map(|e| e.target));
    }
    Ok(found)
}
