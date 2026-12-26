//! Differences between two commits by stable identity.
use super::{
    edge::Outgoing,
    schema::Map,
    tree::{self, Delta},
    view::{Graph, Occurrence},
};
use crate::snapshot::{Error, Id};
use std::collections::BTreeMap;

/// One changed item. An absent side is an insertion or a removal.
#[derive(Clone, Debug, PartialEq)]
pub struct Change<T> {
    /// Stable identity.
    pub id: Id,
    /// Value in the first graph.
    pub before: Option<T>,
    /// Value in the second graph.
    pub after: Option<T>,
}
/// Every changed occurrence and use, in ID order.
#[derive(Clone, Debug, PartialEq)]
pub struct Diff<'a> {
    /// Occurrences whose declaration changed.
    pub nodes: Vec<Change<Occurrence<'a>>>,
    /// Uses whose declaration or slot changed.
    pub edges: Vec<Change<Outgoing<'a>>>,
}
/// Changed entries of one map.
pub(crate) fn changed<'a>(a: &Graph<'a>, b: &Graph<'a>, map: Map) -> Result<Vec<Delta<'a>>, Error> {
    changed_within(a, b, map, &mut |_| Ok(()))
}
fn changed_within<'a, E: From<Error>>(
    a: &Graph<'a>,
    b: &Graph<'a>,
    map: Map,
    gate: &mut impl FnMut(usize) -> Result<(), E>,
) -> Result<Vec<Delta<'a>>, E> {
    let (before, after) = (&a.roots()[map], &b.roots()[map]);
    tree::diff(a.store(), map.shape(), before, after, gate)
}
/// Compare two commits in one store, skipping every chunk they share.
pub fn diff<'a>(a: &Graph<'a>, b: &Graph<'a>) -> Result<Diff<'a>, Error> {
    diff_within(a, b, |_| Ok(()))
}
/// Like [`diff`]. The gate is asked before each step, with the number of uses
/// that it looks at, and can end the comparison.
pub(crate) fn diff_within<'a, E: From<Error>>(
    a: &Graph<'a>,
    b: &Graph<'a>,
    mut gate: impl FnMut(usize) -> Result<(), E>,
) -> Result<Diff<'a>, E> {
    let nodes = changed_within(a, b, Map::Nodes, &mut |_| gate(0))?
        .into_iter()
        .map(|d| {
            let decode = |v: Option<&'a [u8]>| v.map(|v| Occurrence::decode(d.key, v)).transpose();
            Ok(Change {
                id: d.key[0],
                before: decode(d.before)?,
                after: decode(d.after)?,
            })
        })
        .collect::<Result<_, Error>>()?;
    // Slots are positions. Pair both sides by edge identity instead.
    let mut edges: BTreeMap<Id, Change<Outgoing<'a>>> = BTreeMap::new();
    let blank = |id| Change {
        id,
        before: None,
        after: None,
    };
    for d in changed_within(a, b, Map::Forward, &mut gate)? {
        if let Some(value) = d.before {
            let u = Outgoing::decode(d.key, value)?;
            edges.entry(u.id).or_insert(blank(u.id)).before = Some(u);
        }
        if let Some(value) = d.after {
            let u = Outgoing::decode(d.key, value)?;
            edges.entry(u.id).or_insert(blank(u.id)).after = Some(u);
        }
    }
    let edges = edges.into_values().collect();
    Ok(Diff { nodes, edges })
}
