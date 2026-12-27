//! Whether an edited graph differs from the original only inside a region.
use super::boundary::{boundary, Boundary, Part};
use crate::{
    ordered2::{diff, Change, Graph, Outgoing},
    Error, Id,
};
use std::{collections::BTreeSet, error, fmt};

/// Why a proposal is not a replacement of its region.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Misfit {
    /// It changes nothing.
    Unchanged,
    /// It changes or removes an occurrence outside the region.
    Occurrence(Id),
    /// It changes a use outside the region. Only the target and the port of a
    /// use that read the region may change, and it must still read the region.
    Use(Id),
    /// This use reads an occurrence outside that the region did not read before.
    /// Another port of one that it did read is allowed.
    Input(Id),
}
impl fmt::Display for Misfit {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unchanged => f.write_str("the proposal changes nothing"),
            Self::Occurrence(id) => write!(f, "occurrence {id} outside the region would change"),
            Self::Use(id) => write!(f, "use {id} outside the region would change"),
            Self::Input(id) => write!(f, "use {id} reads something the region did not read"),
        }
    }
}
impl error::Error for Misfit {}
/// How a replacement sits in the graph.
pub(super) struct Placed {
    pub before: Part,
    /// What is left of the region, with everything that was added.
    pub after: Part,
}
/// Judge a proposal by what it did, not by how its edits were phrased.
pub(super) fn fit(
    original: &Graph<'_>,
    candidate: &Graph<'_>,
    region: &BTreeSet<Id>,
) -> Result<Result<Placed, Misfit>, Error> {
    let before = boundary(original, region)?;
    if original.state() == candidate.state() {
        return Ok(Err(Misfit::Unchanged));
    }
    let changes = diff(original, candidate)?;
    let mut left = region.clone();
    for change in &changes.nodes {
        let is_new = change.before.is_none();
        if !is_new && !region.contains(&change.id) {
            return Ok(Err(Misfit::Occurrence(change.id)));
        }
        match change.after {
            Some(_) => left.insert(change.id),
            None => left.remove(&change.id),
        };
    }
    let is_kept = |change: &Change<Outgoing<'_>>| {
        let (Some(old), Some(new)) = (&change.before, &change.after) else {
            return false;
        };
        let expected = Outgoing {
            target: new.target,
            port: new.port,
            ..*old
        };
        same(&expected, new) && region.contains(&old.target) && left.contains(&new.target)
    };
    for change in &changes.edges {
        let sides = [&change.before, &change.after];
        let mut owners = sides.into_iter().flatten().map(|e| e.owner);
        let is_inside = owners.all(|id| region.contains(&id) || left.contains(&id));
        if !is_inside && !is_kept(change) {
            return Ok(Err(Misfit::Use(change.id)));
        }
    }
    let after = match left.is_empty() {
        true => Boundary::default(),
        false => boundary(candidate, &left)?,
    };
    let known: BTreeSet<Id> = before.inputs.iter().map(|e| e.target).collect();
    let foreign = after.inputs.iter().find(|e| !known.contains(&e.target));
    if let Some(input) = foreign {
        return Ok(Err(Misfit::Input(input.edge)));
    }
    Ok(Ok(Placed {
        before: Part {
            region: region.clone(),
            boundary: before,
        },
        after: Part {
            region: left,
            boundary: after,
        },
    }))
}
/// Weights are compared by their bits, so signed zeros differ.
fn same(a: &Outgoing<'_>, b: &Outgoing<'_>) -> bool {
    a == b && a.weight.to_bits() == b.weight.to_bits()
}
/// Occurrences of a region that nothing outside depends on, even indirectly.
pub(super) fn unused(graph: &Graph<'_>, part: &Part) -> Result<BTreeSet<Id>, Error> {
    let mut unused = part.region.clone();
    let mut todo: Vec<Id> = part.boundary.outputs.iter().map(|e| e.target).collect();
    while let Some(id) = todo.pop() {
        if unused.remove(&id) {
            todo.extend(graph.row(id)?.uses().iter().map(|e| e.target));
        }
    }
    Ok(unused)
}
