//! The commit graph: ancestry, merge bases and compaction.
use super::{
    header::Header,
    schema::{Map, Roots},
    segment::Segment,
    store::Store,
    tree,
};
use crate::snapshot::{Error, Pin};
use std::collections::{BTreeMap, BTreeSet};

/// Load the given commits and all their ancestors, each once.
pub(crate) fn ancestry(
    store: &Store<'_>,
    tips: &[Pin],
    limit: usize,
) -> Result<BTreeMap<Pin, Header>, Error> {
    let mut out = BTreeMap::new();
    let mut todo = tips.to_vec();
    while let Some(pin) = todo.pop() {
        if out.contains_key(&pin) {
            continue;
        }
        if out.len() == limit {
            return Err(Error::Limit);
        }
        let header = Header::load(store, &pin)?;
        todo.extend(&header.parents);
        out.insert(pin, header);
    }
    Ok(out)
}
/// The single latest common ancestor. Criss-cross histories can have several.
/// Refuse those as unsupported instead of choosing one.
pub(crate) fn merge_base(store: &Store<'_>, a: Pin, b: Pin, limit: usize) -> Result<Pin, Error> {
    let theirs = ancestry(store, &[b], limit)?;
    let mut common = ancestry(store, &[a], limit)?;
    common.retain(|pin, _| theirs.contains_key(pin));
    // Ancestors of a common commit are common too, so one step is enough.
    let covered: BTreeSet<Pin> = common.values().flat_map(|h| &h.parents).copied().collect();
    let mut latest = common.into_keys().filter(|pin| !covered.contains(pin));
    match (latest.next(), latest.next()) {
        (Some(base), None) => Ok(base),
        (None, _) => Err(Error::Missing),
        _ => Err(Error::Unsupported),
    }
}
/// Copy exactly the objects needed by the given commits and their ancestors.
/// The output depends on that set alone, not on how the store was filled.
pub fn compact(store: &Store<'_>, tips: &[Pin], limit: usize) -> Result<Segment, Error> {
    let mut seen = BTreeSet::new();
    for (pin, header) in ancestry(store, tips, limit)? {
        seen.extend([pin, header.state, header.changes]);
        let roots = Roots::load(store, &header.state)?;
        for map in Map::ALL {
            tree::reach(store, map.shape(), &roots[map], &mut seen)?;
        }
    }
    store.pack(&seen)
}
