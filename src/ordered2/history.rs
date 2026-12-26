//! The commit graph: ancestry, merge bases and compaction.
use super::{
    failure::Failure,
    header::Header,
    schema::{Map, Roots},
    segment::Segment,
    store::Store,
    tree,
};
use crate::snapshot::{Error, Pin};
use std::{
    collections::{BTreeMap, BTreeSet, HashSet, VecDeque},
    io::Write,
};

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
/// Look for a commit in the history of another one, nearest first.
pub(crate) fn find_ancestor(
    store: &Store<'_>,
    from: Pin,
    wanted: Pin,
    limit: usize,
) -> Result<(), Error> {
    let (mut seen, mut todo) = (BTreeSet::from([from]), VecDeque::from([from]));
    let mut searched = 0;
    while let Some(pin) = todo.pop_front() {
        if searched == limit {
            return Err(Error::Limit);
        }
        searched += 1;
        if pin == wanted {
            return Ok(());
        }
        let parents = Header::load(store, &pin)?.parents;
        todo.extend(parents.into_iter().filter(|pin| seen.insert(*pin)));
    }
    Err(Error::Missing)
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
pub fn compact(store: &Store<'_>, tips: &[Pin], limit: usize) -> Result<Segment, Failure> {
    let mut bytes = vec![];
    let pin = compact_to(store, tips, limit, &mut bytes)?;
    Ok(Segment::from_parts(pin, bytes))
}
/// Compact straight into a file or other destination. A failed write leaves
/// an incomplete destination that the caller must discard.
pub fn compact_to(
    store: &Store<'_>,
    tips: &[Pin],
    limit: usize,
    out: &mut impl Write,
) -> Result<Pin, Failure> {
    let (mut named, mut order) = (HashSet::new(), vec![]);
    let mut name = |pin| {
        if named.insert(pin) {
            order.push(pin);
        }
    };
    // Apart from what is only named. A forged commit can name the chunks of
    // another one as something that has nothing below it.
    let mut walked = HashSet::new();
    for (pin, header) in ancestry(store, tips, limit)? {
        for object in [pin, header.state, header.changes] {
            name(object);
        }
        let roots = Roots::load(store, &header.state)?;
        for map in Map::ALL {
            tree::reach(store, map.shape(), &roots[map], &mut walked, &mut name)?;
        }
    }
    store.pack(&order, out)
}
