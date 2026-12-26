//! Visit everything that some nodes reach, once each and within a bound.
//!
//! The caller owns the graph and says at each node whether to go on from it.
//! The order is part of the outcome, since results are often written down as
//! they are found, so there are three to choose from.
//!
//! ```
//! use knotrail::walk::{walk, Order, Step};
//!
//! let uses = [vec![1, 2], vec![3], vec![3, 0], vec![]];
//! let mut found = vec![];
//! let mut left = 10;
//! let free = walk(
//!     Order::Breadth,
//!     [0],
//!     |_| u32::checked_sub(left, 1).map(|n| left = n).ok_or("too much work"),
//!     |node| {
//!         found.push(node);
//!         let next: &[usize] = &uses[node];
//!         Ok(match next {
//!             [] => Step::Done(node),
//!             _ => Step::Into(next.iter().copied()),
//!         })
//!     },
//! )?;
//! assert_eq!((free, found, left), (Some(3), vec![0, 1, 2, 3], 4));
//! # Ok::<(), &str>(())
//! ```
use std::{
    collections::{HashSet, VecDeque},
    hash::Hash,
};

/// Which node comes next. Roots and neighbours keep the order in which they are
/// given.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Order {
    /// The one found first. A node counts as seen once it is found.
    Breadth,
    /// The one found last. A node counts as seen once it is found, so it keeps
    /// the place at which it was found first.
    Newest,
    /// The one found last, where a node counts as seen only once it is visited.
    /// This is depth first, and the last neighbour comes first. A node waits
    /// once for each time it is found.
    Depth,
}
/// How to go on after visiting a node.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Step<I, T> {
    /// To these neighbours. Repeats are allowed.
    Into(I),
    /// Not beyond this node. Nothing behind it is looked at from here.
    Past,
    /// No further at all.
    Done(T),
}
/// What a walk holds in memory at some moment, in nodes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct Held {
    /// Nodes that count as seen.
    pub seen: usize,
    /// Entries for nodes still to visit, with those that wait more than once.
    pub waiting: usize,
}
/// Visit each node that the roots reach once. Returns what [`Step::Done`] gave,
/// or None at the end.
///
/// `charge` is called before each time that a node is compared with those seen,
/// also for one that was. The first error, from either callback, is returned at
/// once, and nothing is called after it. There is no recursion.
///
/// The outcome and the order of all calls depend only on what the callbacks
/// return.
pub fn walk<N, I, T, E>(
    order: Order,
    roots: impl IntoIterator<Item = N>,
    mut charge: impl FnMut(Held) -> Result<(), E>,
    mut visit: impl FnMut(N) -> Result<Step<I, T>, E>,
) -> Result<Option<T>, E>
where
    N: Copy + Eq + Hash,
    I: IntoIterator<Item = N>,
{
    let mut seen = HashSet::new();
    let mut waiting = VecDeque::new();
    let mut is_new = |node, waiting: usize| {
        let held = Held {
            seen: seen.len(),
            waiting,
        };
        charge(held).map(|()| seen.insert(node))
    };
    let marks_found = order != Order::Depth;
    for node in roots {
        if !marks_found || is_new(node, waiting.len())? {
            waiting.push_back(node);
        }
    }
    let next = |waiting: &mut VecDeque<N>| match order {
        Order::Breadth => waiting.pop_front(),
        Order::Newest | Order::Depth => waiting.pop_back(),
    };
    while let Some(node) = next(&mut waiting) {
        if !marks_found && !is_new(node, waiting.len())? {
            continue;
        }
        match visit(node)? {
            Step::Into(neighbours) => {
                for node in neighbours {
                    if !marks_found || is_new(node, waiting.len())? {
                        waiting.push_back(node);
                    }
                }
            }
            Step::Past => {}
            Step::Done(value) => return Ok(Some(value)),
        }
    }
    Ok(None)
}
