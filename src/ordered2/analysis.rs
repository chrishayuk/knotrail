//! What reaches what in one version of a graph.
//!
//! The caller says which uses count, because the graph does not know which are
//! delayed. Uses that do not count are read and charged for like any other.
//!
//! Every function takes a limit on the uses that it may read. It refuses with
//! [`Error::Limit`] before it reads one more. There is no recursion, and equal
//! graphs give equal answers in the same order. A graph that was never audited
//! gives an error or an answer about what its maps say, but ends all the same.
use super::{
    edge::Outgoing,
    schema::{slot_key, use_key, Map, START},
    view::{Graph, Lookups, Maps},
};
use crate::{
    walk::{walk, Order, Step},
    Error, Id,
};
use std::{
    cmp::Reverse,
    collections::{hash_map::Entry, BinaryHeap, HashMap},
    error, fmt,
};

/// Which way to follow the uses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    /// From a reader to what it reads.
    Inputs,
    /// From what is read to its readers.
    Readers,
}
/// Why there is no order.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Unordered {
    /// The graph cannot be read, or the limit is reached.
    Graph(Error),
    /// Each of these reads the next one, and the last reads the first. The
    /// lowest ID comes first. There can be other cycles.
    Cycle(Vec<Id>),
}
impl From<Error> for Unordered {
    fn from(error: Error) -> Self {
        Self::Graph(error)
    }
}
impl fmt::Display for Unordered {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Graph(error) => error.fmt(f),
            Self::Cycle(ids) => {
                f.write_str("a cycle:")?;
                ids.iter().try_for_each(|id| write!(f, " {id} reads"))?;
                ids.first().map_or(Ok(()), |id| write!(f, " {id}"))
            }
        }
    }
}
impl error::Error for Unordered {}

/// These occurrences and all that they reach, once each.
///
/// The given ones come first, in the order given. The others follow by the
/// least number of uses that lead to them. Those equally far away are in the
/// order of whoever leads to them first, and then by slot for inputs and by ID
/// for readers.
///
/// Towards the readers, a use is read twice: once to find its owner, and once
/// in the owner's row, which is read whole. So twice the uses of the graph is
/// always enough. Towards the inputs, once is.
pub fn reach(
    graph: &Graph<'_>,
    from: impl IntoIterator<Item = Id>,
    direction: Direction,
    counts: impl FnMut(&Outgoing<'_>) -> bool,
    limit: u64,
) -> Result<Vec<Id>, Error> {
    let mut reads = Reads::new(graph, counts, limit);
    let mut targets = HashMap::new();
    let mut found = vec![];
    walk(
        Order::Breadth,
        from,
        |_| Ok(()),
        |id| {
            found.push(id);
            let next = match direction {
                Direction::Inputs => reads.inputs(id)?,
                Direction::Readers => reads.readers(id, &mut targets)?,
            };
            Ok(Step::<_, ()>::Into(next))
        },
    )?;
    Ok(found)
}
/// The fewest uses through which one occurrence depends on another, from the
/// reader on. None if it does not, and nothing in between if both are the same.
///
/// Of several shortest ways it is the one with the lower slot where they part.
pub fn path<'a>(
    graph: &Graph<'a>,
    from: Id,
    to: Id,
    counts: impl FnMut(&Outgoing<'_>) -> bool,
    limit: u64,
) -> Result<Option<Vec<Outgoing<'a>>>, Error> {
    let mut reads = Reads::new(graph, counts, limit);
    for id in [from, to] {
        reads.expect(id)?;
    }
    if from == to {
        return Ok(Some(vec![]));
    }
    // The use that led to each occurrence first.
    let mut first: HashMap<Id, Outgoing<'a>> = HashMap::new();
    let is_found = walk(
        Order::Breadth,
        [from],
        |_| Ok(()),
        |id| {
            let row = reads.row(id)?;
            for edge in row.iter().filter(|edge| edge.target != from) {
                first.entry(edge.target).or_insert(*edge);
            }
            Ok::<_, Error>(match first.contains_key(&to) {
                true => Step::Done(()),
                false => Step::Into(row.into_iter().map(|edge| edge.target)),
            })
        },
    )?;
    if is_found.is_none() {
        return Ok(None);
    }
    let back = |edge: &Outgoing<'a>| first.get(&edge.owner).copied();
    let mut path: Vec<_> = std::iter::successors(first.get(&to).copied(), back).collect();
    path.reverse();
    Ok(Some(path))
}
/// Every occurrence of a graph, each after all that it reads. Of those that
/// could come next, the lowest ID does.
///
/// This reads each use once, and lists all occurrences whatever the limit.
pub fn order(
    graph: &Graph<'_>,
    mut counts: impl FnMut(&Outgoing<'_>) -> bool,
    limit: u64,
) -> Result<Vec<Id>, Unordered> {
    let mut nodes: Vec<Id> = vec![];
    graph.scan(Map::Nodes, &START, |[id, ..], _| {
        nodes.push(id);
        Ok(true)
    })?;
    let place = |id| nodes.binary_search(&id).map_err(|_| Error::Invalid);
    // Places of a reader and of what it reads, by reader and slot.
    let mut uses: Vec<(usize, usize)> = vec![];
    let mut left = limit;
    graph.scan(Map::Forward, &START, |key, bytes| {
        charge(&mut left)?;
        let edge = Outgoing::decode(key, bytes)?;
        if counts(&edge) {
            uses.push((place(edge.owner)?, place(edge.target)?));
        }
        Ok(true)
    })?;
    // How many uses of each lead to something that has no place yet.
    let mut waits = vec![0_usize; nodes.len()];
    uses.iter().for_each(|(owner, _)| waits[*owner] += 1);
    let mut by_target = uses.clone();
    by_target.sort_unstable_by_key(|(_, target)| *target);
    let is_ready = |at: &usize| waits[*at] == 0;
    let mut ready: BinaryHeap<_> = (0..nodes.len()).filter(is_ready).map(Reverse).collect();
    let mut ordered = Vec::with_capacity(nodes.len());
    while let Some(Reverse(at)) = ready.pop() {
        ordered.push(nodes[at]);
        let start = by_target.partition_point(|(_, target)| *target < at);
        let readers = by_target[start..].iter();
        for (owner, _) in readers.take_while(|(_, target)| *target == at) {
            waits[*owner] -= 1;
            if waits[*owner] == 0 {
                ready.push(Reverse(*owner));
            }
        }
    }
    match waits.iter().position(|open| *open > 0) {
        None => Ok(ordered),
        Some(start) => {
            let cycle = cycle(&uses, &waits, start);
            Err(Unordered::Cycle(
                cycle.into_iter().map(|at| nodes[at]).collect(),
            ))
        }
    }
}
/// The cycle that is met first from a place that waits, by way of the first use
/// of each that waits too.
fn cycle(uses: &[(usize, usize)], waits: &[usize], start: usize) -> Vec<usize> {
    let mut met: HashMap<usize, usize> = HashMap::new();
    let mut way = vec![];
    let mut at = start;
    while !met.contains_key(&at) {
        met.insert(at, way.len());
        way.push(at);
        let row = uses.partition_point(|(owner, _)| *owner < at);
        // Whoever waits reads something that waits.
        let mut inputs = uses[row..].iter().map(|(_, target)| *target);
        at = inputs.find(|target| waits[*target] > 0).unwrap_or(at);
    }
    let mut cycle = way.split_off(met[&at]);
    let lowest = (0..cycle.len()).min_by_key(|i| cycle[*i]).unwrap_or(0);
    cycle.rotate_left(lowest);
    cycle
}
fn charge(left: &mut u64) -> Result<(), Error> {
    *left = left.checked_sub(1).ok_or(Error::Limit)?;
    Ok(())
}
/// Reads the uses that count, within a limit.
struct Reads<'a, F> {
    lookups: Lookups<'a>,
    counts: F,
    left: u64,
}
impl<'a, F: FnMut(&Outgoing<'_>) -> bool> Reads<'a, F> {
    fn new(graph: &Graph<'a>, counts: F, limit: u64) -> Self {
        Self {
            lookups: Lookups::new(*graph),
            counts,
            left: limit,
        }
    }
    fn expect(&self, id: Id) -> Result<(), Error> {
        let is_known = self.lookups.has_node(id)?;
        is_known.then_some(()).ok_or(Error::Missing)
    }
    /// In slot order.
    fn row(&mut self, id: Id) -> Result<Vec<Outgoing<'a>>, Error> {
        let (counts, left) = (&mut self.counts, &mut self.left);
        let (mut row, mut slot) = (vec![], 0);
        self.lookups
            .walk(Map::Forward, &slot_key(id, 0), |key, bytes| {
                if key[0] != id {
                    return Ok(false);
                }
                charge(left)?;
                if key != slot_key(id, slot) {
                    return Err(Error::Invalid);
                }
                slot += 1;
                let edge = Outgoing::decode(key, bytes)?;
                if counts(&edge) {
                    row.push(edge);
                }
                Ok(true)
            })?;
        // Only an empty row leaves open whether there is such an occurrence.
        if slot == 0 {
            self.expect(id)?;
        }
        Ok(row)
    }
    fn inputs(&mut self, id: Id) -> Result<Vec<Id>, Error> {
        Ok(self.row(id)?.iter().map(|edge| edge.target).collect())
    }
    /// In ascending order. Keeps the sorted targets of every row that it reads,
    /// so that it reads none twice.
    fn readers(&mut self, id: Id, targets: &mut HashMap<Id, Vec<Id>>) -> Result<Vec<Id>, Error> {
        let left = &mut self.left;
        let mut owners = vec![];
        self.lookups
            .walk(Map::Reverse, &use_key(id, 0, 0), |[target, owner, _], _| {
                if target != id {
                    return Ok(false);
                }
                charge(left)?;
                if owners.last() != Some(&owner) {
                    owners.push(owner);
                }
                Ok(true)
            })?;
        if owners.is_empty() {
            self.expect(id)?;
        }
        let mut readers = vec![];
        for owner in owners {
            let inputs = match targets.entry(owner) {
                Entry::Occupied(known) => known.into_mut(),
                Entry::Vacant(new) => {
                    let mut inputs = self.inputs(owner)?;
                    inputs.sort_unstable();
                    inputs.dedup();
                    new.insert(inputs)
                }
            };
            if inputs.binary_search(&id).is_ok() {
                readers.push(owner);
            }
        }
        Ok(readers)
    }
}
#[cfg(doctest)]
#[doc = include_str!("../../docs/ordered2.md")]
struct Guide;
