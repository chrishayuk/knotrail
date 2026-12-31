//! The commit graph: ancestry, merge bases and compaction.
#[cfg(feature = "dense")]
use super::schema::Derived;
use super::{
    failure::Failure,
    header::Header,
    schema::{Map, Roots},
    segment::Segment,
    store::Store,
    tree,
};
use crate::{Error, Pin};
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
    beyond(store, &HashSet::new(), tips, limit)
}
/// The same without what is known already, which has to have all its ancestors.
fn beyond(
    store: &Store<'_>,
    known: &HashSet<Pin>,
    tips: &[Pin],
    limit: usize,
) -> Result<BTreeMap<Pin, Header>, Error> {
    let mut out = BTreeMap::new();
    let mut todo = tips.to_vec();
    for tip in tips {
        Header::asked(store, tip)?;
    }
    while let Some(pin) = todo.pop() {
        if known.contains(&pin) || out.contains_key(&pin) {
            continue;
        }
        if known.len() + out.len() >= limit {
            return Err(Error::Limit);
        }
        let header = Header::load(store, &pin)?;
        todo.extend(&header.parents);
        out.insert(pin, header);
    }
    Ok(out)
}
/// Whether a commit is in the history of another one, nearest first.
pub(crate) fn find_ancestor(
    store: &Store<'_>,
    from: Pin,
    wanted: Pin,
    limit: usize,
) -> Result<bool, Error> {
    Header::asked(store, &from)?;
    let (mut seen, mut todo) = (BTreeSet::from([from]), VecDeque::from([from]));
    let mut searched = 0;
    while let Some(pin) = todo.pop_front() {
        if searched == limit {
            return Err(Error::Limit);
        }
        searched += 1;
        if pin == wanted {
            return Ok(true);
        }
        let parents = Header::load(store, &pin)?.parents;
        todo.extend(parents.into_iter().filter(|pin| seen.insert(*pin)));
    }
    Ok(false)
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
    let order = Walk::default().add(store, tips, limit)?;
    store.pack(&order.pins, out)
}
/// Objects in the order of a walk, each once.
#[derive(Default)]
pub(crate) struct Order {
    pub pins: Vec<Pin>,
    /// The map that each was met in first, if it is a part of one.
    maps: Vec<Option<Map>>,
}
#[cfg(feature = "dense")]
impl Order {
    /// Those of an index, or without it those that are of none.
    pub fn of(&self, derived: Option<Derived>) -> Vec<Pin> {
        let all = self.pins.iter().zip(&self.maps);
        let is_wanted = |map: &Option<Map>| match derived {
            Some(derived) => *map == Some(derived.map()),
            None => Derived::ALL.iter().all(|d| *map != Some(d.map())),
        };
        all.filter(|(_, map)| is_wanted(map))
            .map(|(pin, _)| *pin)
            .collect()
    }
}
/// What some commits need, and what further ones need besides.
#[derive(Default)]
pub(crate) struct Walk {
    /// Indexes that are passed over, whether they are there or not.
    #[cfg(feature = "dense")]
    pub without: Vec<Derived>,
    commits: HashSet<Pin>,
    named: HashSet<Pin>,
    /// Apart from what is only named. A forged commit can name the chunks of
    /// another one as something that has nothing below it.
    walked: HashSet<Pin>,
}
impl Walk {
    /// Whether all of these commits were added.
    #[cfg(feature = "sqlite")]
    pub fn has(&self, commits: &[Pin]) -> bool {
        commits.iter().all(|pin| self.commits.contains(pin))
    }
    /// Every object that these commits and their ancestors need and that was not
    /// given before, each once.
    pub fn add(&mut self, store: &Store<'_>, tips: &[Pin], limit: usize) -> Result<Order, Error> {
        let mut order = Order::default();
        let mut name = |pin, map| {
            if self.named.insert(pin) {
                order.pins.push(pin);
                order.maps.push(map);
            }
        };
        for (pin, header) in beyond(store, &self.commits, tips, limit)? {
            for object in [pin, header.state, header.changes] {
                name(object, None);
            }
            let roots = Roots::load(store, &header.state)?;
            for map in Map::ALL {
                #[cfg(feature = "dense")]
                if self.without.iter().any(|derived| derived.map() == map) {
                    continue;
                }
                let name = |pin| name(pin, Some(map));
                let done = tree::reach(store, map.shape(), &roots[map], &mut self.walked, name);
                store.explain(map, done)?;
            }
            self.commits.insert(pin);
        }
        Ok(order)
    }
}
