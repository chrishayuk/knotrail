//! Complete construction of a graph from its authoritative records.
use super::{
    edge::Outgoing,
    record::Record,
    schema::{edge_key, node_key, slot_key, use_key, Map, Roots, START},
    store::Stage,
    tree::{self, Key},
};
use crate::snapshot::Error;

/// Sorted entries of one map.
pub(crate) type Entries = Vec<(Key, Vec<u8>)>;

/// Validate complete declarations and forward rows, derive both indexes from
/// them and build every map from nothing.
pub(crate) fn assemble(
    stage: &mut Stage<'_>,
    nodes: &[(Key, Vec<u8>)],
    forward: &[(Key, Vec<u8>)],
) -> Result<Roots, Error> {
    for (key, value) in nodes {
        Record::decode(value)?;
        if *key == node_key(0) {
            return Err(Error::Invalid);
        }
    }
    let known = |id| nodes.binary_search_by_key(&node_key(id), |n| n.0).is_ok();
    let mut reverse = Vec::with_capacity(forward.len());
    let mut edges = Vec::with_capacity(forward.len());
    let mut expected = START;
    for (key, value) in forward {
        let u = Outgoing::decode(*key, value)?;
        // Slots count from zero without gaps.
        if *key != expected && *key != slot_key(u.owner, 0) {
            return Err(Error::Invalid);
        }
        if !known(u.owner) || !known(u.target) {
            return Err(Error::Invalid);
        }
        expected = slot_key(u.owner, u.slot + 1);
        reverse.push((use_key(u.target, u.owner, u.id), []));
        edges.push((edge_key(u.id), u.owner.to_le_bytes()));
    }
    reverse.sort_unstable();
    edges.sort_unstable();
    let borrow = |entries: &[(Key, Vec<u8>)], stage: &mut Stage<'_>, map: Map| {
        let entries = entries.iter().map(|(k, v)| (*k, v));
        tree::build(stage, map.shape(), entries)
    };
    // Building refuses repeated keys, so a repeated edge ID fails here.
    Roots::try_from_fn(|map| match map {
        Map::Nodes => borrow(nodes, stage, map),
        Map::Forward => borrow(forward, stage, map),
        Map::Reverse => tree::build(stage, map.shape(), reverse.iter().copied()),
        Map::Edges => tree::build(stage, map.shape(), edges.iter().copied()),
    })
}
