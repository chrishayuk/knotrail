//! Keep part of the newest nodes and close the gaps in their numbers.
//!
//! Temporary work often adds nodes to the end of a graph whose nodes are
//! numbered by position, and keeps only some of them. [`keep`] finds what has to
//! stay with those and gives them the lowest free numbers without changing
//! their order. The caller then moves its nodes and rewrites its references
//! with the [`Renumbering`].
//!
//! ```
//! use knotrail::compact::keep;
//!
//! // Nodes 0 and 1 are older. Node 4 needs 2, which needs 0.
//! let reads = [vec![], vec![0], vec![0], vec![1], vec![2]];
//! let new = keep(2..5, &[4], |node, reach| {
//!     reads[node].iter().for_each(|other| reach(*other));
//! })?;
//! assert_eq!([0, 1, 2, 3, 4].map(|n| new.get(n)), [Some(0), Some(1), Some(2), None, Some(3)]);
//! assert_eq!((new.kept(), new.released()), (2, 1));
//! # Ok::<(), knotrail::compact::Outside>(())
//! ```
use std::{error, fmt, ops::Range};

/// A node to be kept is not in the range.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Outside(pub usize);
impl fmt::Display for Outside {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "node {} is not in the range", self.0)
    }
}
impl error::Error for Outside {}

/// The number that each node has afterwards. Nodes before the range keep
/// theirs. A released number can be given to another node later, so do not hold
/// on to old ones.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Renumbering {
    start: usize,
    new: Vec<Option<usize>>,
    kept: usize,
}
impl Renumbering {
    /// The new number, or None if the node was released or never existed.
    pub fn get(&self, node: usize) -> Option<usize> {
        match node.checked_sub(self.start) {
            None => Some(node),
            Some(offset) => self.new.get(offset).copied().flatten(),
        }
    }
    /// Old and new numbers of the kept nodes in the range, in order.
    pub fn moves(&self) -> impl DoubleEndedIterator<Item = (usize, usize)> + '_ {
        let all = self.new.iter().enumerate();
        all.filter_map(|(offset, new)| Some((self.start + offset, (*new)?)))
    }
    /// How many nodes in the range were kept.
    pub fn kept(&self) -> usize {
        self.kept
    }
    /// How many were released.
    pub fn released(&self) -> usize {
        self.new.len() - self.kept
    }
}

/// Keep some nodes of a range with everything in it that they reach. **The
/// range has to run to the last node**, and `nodes` has to include every node in
/// it that an older one refers to. `reaches` reports what one node refers to directly, repeats and older
/// nodes included. It is called once for each kept node.
///
/// Nothing is changed here, so the caller can still refuse the outcome.
pub fn keep(
    range: Range<usize>,
    nodes: &[usize],
    mut reaches: impl FnMut(usize, &mut dyn FnMut(usize)),
) -> Result<Renumbering, Outside> {
    if let Some(node) = nodes.iter().find(|node| !range.contains(node)) {
        return Err(Outside(*node));
    }
    let start = range.start;
    let mut new = vec![None; range.len()];
    let mut todo = vec![];
    let mut add = |node: usize, todo: &mut Vec<usize>| {
        if range.contains(&node) && new[node - start].replace(node).is_none() {
            todo.push(node);
        }
    };
    nodes.iter().for_each(|node| add(*node, &mut todo));
    while let Some(node) = todo.pop() {
        reaches(node, &mut |other| add(other, &mut todo));
    }
    let mut kept = 0;
    for number in new.iter_mut().flatten() {
        *number = start + kept;
        kept += 1;
    }
    Ok(Renumbering { start, new, kept })
}
