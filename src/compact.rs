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
    /// The nodes that it was made for, by their old numbers.
    pub fn range(&self) -> Range<usize> {
        self.start..self.start + self.new.len()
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

/// Why [`keep_at_most`] kept nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum NotKept {
    /// See [`Outside`].
    Outside(usize),
    /// More nodes would have to stay than allowed.
    TooMany,
}
impl fmt::Display for NotKept {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Outside(node) => Outside(*node).fmt(f),
            Self::TooMany => f.write_str("more nodes would have to stay than allowed"),
        }
    }
}
impl error::Error for NotKept {}

/// Keep some nodes of a range with everything in it that they reach. **The
/// range has to run to the last node**, and `nodes` has to include every node in
/// it that an older one refers to. `reaches` reports what one node refers to
/// directly, repeats and older nodes included. It is called once for each kept
/// node.
///
/// Nothing is changed here, so the caller can still refuse the outcome.
pub fn keep(
    range: Range<usize>,
    nodes: &[usize],
    reaches: impl FnMut(usize, &mut dyn FnMut(usize)),
) -> Result<Renumbering, Outside> {
    keep_at_most(usize::MAX, range, nodes, reaches).map_err(|refused| match refused {
        NotKept::Outside(node) => Outside(node),
        NotKept::TooMany => unreachable!("a range has no more nodes than numbers"),
    })
}
/// Like [`keep`], but refuse once more than `most` nodes would stay.
///
/// `reaches` is then called at most `most` times, and a refusal has taken one
/// bit for each node of the range. The table of new numbers is only built
/// afterwards.
pub fn keep_at_most(
    most: usize,
    range: Range<usize>,
    nodes: &[usize],
    mut reaches: impl FnMut(usize, &mut dyn FnMut(usize)),
) -> Result<Renumbering, NotKept> {
    if let Some(node) = nodes.iter().find(|node| !range.contains(node)) {
        return Err(NotKept::Outside(*node));
    }
    let mut found = Found {
        start: range.start,
        stays: vec![0; range.len().div_ceil(WORD)],
        kept: 0,
        todo: vec![],
    };
    nodes.iter().for_each(|node| found.add(&range, *node));
    while found.kept <= most {
        let Some(node) = found.todo.pop() else {
            return Ok(found.renumbered(range.len()));
        };
        reaches(node, &mut |other| found.add(&range, other));
    }
    Err(NotKept::TooMany)
}
const WORD: usize = u64::BITS as usize;
/// Nodes that stay, as far as they are known.
struct Found {
    start: usize,
    /// One bit for each node of the range.
    stays: Vec<u64>,
    kept: usize,
    todo: Vec<usize>,
}
impl Found {
    fn add(&mut self, range: &Range<usize>, node: usize) {
        if !range.contains(&node) {
            return;
        }
        let offset = node - self.start;
        let (word, bit) = (&mut self.stays[offset / WORD], 1 << (offset % WORD));
        if *word & bit == 0 {
            *word |= bit;
            self.kept += 1;
            self.todo.push(node);
        }
    }
    fn renumbered(self, nodes: usize) -> Renumbering {
        let mut next = self.start;
        let number = |offset: usize| {
            let stays = self.stays[offset / WORD] >> (offset % WORD) & 1 == 1;
            stays.then(|| {
                next += 1;
                next - 1
            })
        };
        Renumbering {
            start: self.start,
            new: (0..nodes).map(number).collect(),
            kept: self.kept,
        }
    }
}
