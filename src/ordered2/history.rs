//! The commit graph: ancestry, merge bases and compaction.
use super::{
    failure::Failure,
    header::Header,
    schema::{Map, Roots},
    segment::Segment,
    store::Store,
    tree,
};
#[cfg(feature = "dense")]
use super::{schema::Derived, store::ByPin};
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
/// These commits, each after its parents.
#[cfg(feature = "dense")]
pub(crate) fn in_order(commits: &BTreeMap<Pin, Header>) -> Vec<Pin> {
    let (mut out, mut done) = (vec![], HashSet::new());
    for tip in commits.keys() {
        let mut todo = vec![*tip];
        while let Some(pin) = todo.last() {
            let parents = commits[pin].parents.iter();
            let is_open = |p: &&Pin| !done.contains(*p) && commits.contains_key(*p);
            let before: Vec<_> = parents.filter(is_open).copied().collect();
            if before.is_empty() {
                out.extend(done.insert(*pin).then_some(*pin));
                todo.pop();
            }
            todo.extend(before);
        }
    }
    out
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
    /// For a chunk of a later commit, the one of its first parent at the same place.
    #[cfg(feature = "dense")]
    pub bases: ByPin<Pin>,
    /// The edits and the state of every commit, and the chunks of its uses that were not
    /// given for one before.
    #[cfg(feature = "dense")]
    pub edits: Vec<(Pin, Pin, Vec<Pin>)>,
}
#[cfg(feature = "dense")]
impl Order {
    /// Those of `N`.
    pub fn nodes(&self) -> Vec<Pin> {
        let all = self.pins.iter().zip(&self.maps);
        let nodes = all.filter(|(_, map)| **map == Some(Map::Nodes));
        nodes.map(|(pin, _)| *pin).collect()
    }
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
    /// Give every commit after its parents, and what its chunks replace.
    #[cfg(feature = "dense")]
    pub is_dense: bool,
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
        let mut found = beyond(store, &self.commits, tips, limit)?;
        #[cfg_attr(not(feature = "dense"), allow(unused_mut))]
        let mut pins: Vec<Pin> = found.keys().copied().collect();
        #[cfg(feature = "dense")]
        let mut bases = ByPin::default();
        #[cfg(feature = "dense")]
        if self.is_dense {
            pins = in_order(&found);
        }
        for pin in pins {
            let header = found.remove(&pin).ok_or(Error::Missing)?;
            for object in [pin, header.state, header.changes] {
                name(object, None);
            }
            let roots = Roots::load(store, &header.state)?;
            #[cfg(feature = "dense")]
            let before = match header.parents.first().filter(|_| self.is_dense) {
                Some(parent) => {
                    let state = Header::load(store, parent)?.state;
                    Some(Roots::load(store, &state)?)
                }
                None => None,
            };
            #[cfg(feature = "dense")]
            let mut uses = vec![];
            for map in Map::ALL {
                #[cfg(feature = "dense")]
                if self.without.iter().any(|derived| derived.map() == map) {
                    continue;
                }
                let name = |pin| {
                    #[cfg(feature = "dense")]
                    if self.is_dense && map == Map::Forward {
                        uses.push(pin);
                    }
                    name(pin, Some(map));
                };
                let done = tree::reach(store, map.shape(), &roots[map], &mut self.walked, name);
                store.explain(map, done)?;
                #[cfg(feature = "dense")]
                if let Some(before) = &before {
                    // Nobody needs these to read anything, so what is not as expected is
                    // passed over.
                    let note = |new, old| _ = bases.entry(new).or_insert(old);
                    _ = tree::replaced(store, map.shape(), (before[map], roots[map]), note);
                }
            }
            #[cfg(feature = "dense")]
            if self.is_dense {
                order.edits.push((header.changes, header.state, uses));
            }
            self.commits.insert(pin);
        }
        #[cfg(feature = "dense")]
        {
            order.bases = bases;
        }
        Ok(order)
    }
}
