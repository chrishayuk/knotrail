//! Whether links put some nodes into one line, and that line in order.
//!
//! Where a node is stored and when it arrived say nothing about its order.
//! [`follow`] takes the order from the links alone and refuses anything that is
//! not a single line through exactly the given nodes.
//!
//! ```
//! use knotrail::chain::{follow, Broken, Links};
//!
//! /// Links from each stop to the next.
//! struct Route(Vec<(u32, u32)>);
//! impl Links for Route {
//!     type Node = u32;
//!     type Error = Broken;
//!     fn before(&self, node: u32) -> impl Iterator<Item = u32> {
//!         self.0.iter().filter(move |l| l.1 == node).map(|l| l.0)
//!     }
//!     fn after(&self, node: u32) -> impl Iterator<Item = u32> {
//!         self.0.iter().filter(move |l| l.0 == node).map(|l| l.1)
//!     }
//! }
//! let mut route = Route(vec![(7, 2), (9, 7)]);
//! let mut stops = vec![];
//! follow(&route, &[2, 7, 9], |stop| stops.push(stop))?;
//! assert_eq!(stops, [9, 7, 2]);
//!
//! route.0.push((2, 9));
//! assert_eq!(follow(&route, &[2, 7, 9], |_| ()), Err(Broken::Incomplete));
//! # Ok::<(), Broken>(())
//! ```
use std::{error, fmt};

/// Links between nodes, read as they are needed.
pub trait Links {
    /// Names a node.
    type Node: Copy;
    /// Why reading stopped. It can carry a caller's own refusals, such as a
    /// budget that ran out.
    type Error: From<Broken>;
    /// Nodes that link to this one. At most two are taken.
    fn before(&self, node: Self::Node) -> impl Iterator<Item = Self::Node>;
    /// Nodes that this one links to. At most two are taken.
    fn after(&self, node: Self::Node) -> impl Iterator<Item = Self::Node>;
    /// Whether a node is one of those to be put in order. A link that crosses
    /// this border starts or ends the line. By default there is no border.
    fn is_inside(&self, _node: Self::Node) -> Result<bool, Self::Error> {
        Ok(true)
    }
}

/// Why the nodes are not in one line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Broken {
    /// A node to be put in order is not inside.
    Outside,
    /// More than one link leads to a node or away from it, equal ones
    /// included.
    Branch,
    /// More than one node has nothing before it.
    Starts,
    /// The line does not pass every node exactly once. Some nodes form a loop,
    /// or it leads to a node that was not given.
    Incomplete,
}
impl fmt::Display for Broken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Outside => "a node to be put in order is outside",
            Self::Branch => "a node has more than one link on one side",
            Self::Starts => "there is more than one start",
            Self::Incomplete => "the line does not pass every node once",
        })
    }
}
impl error::Error for Broken {}

/// Visit nodes in the order that their links give. The order in which they are
/// passed in does not matter. No nodes at all are in order.
///
/// Every node is looked at before the first visit. What lies behind is checked
/// on the way, so **an error can come after some visits**. Keep what they do
/// apart until this succeeds. It needs no memory that grows with the line.
pub fn follow<L: Links>(
    links: &L,
    nodes: &[L::Node],
    mut visit: impl FnMut(L::Node),
) -> Result<(), L::Error> {
    let mut next = None;
    for &node in nodes {
        if !links.is_inside(node)? {
            return Err(Broken::Outside.into());
        }
        let mut before = links.before(node);
        let is_start = match before.next() {
            None => true,
            Some(earlier) => !links.is_inside(earlier)?,
        };
        if before.next().is_some() {
            return Err(Broken::Branch.into());
        }
        if is_start && next.replace(node).is_some() {
            return Err(Broken::Starts.into());
        }
    }
    let mut visited = 0;
    while let Some(node) = next {
        if visited == nodes.len() {
            return Err(Broken::Incomplete.into());
        }
        visit(node);
        visited += 1;
        let mut after = links.after(node);
        next = match after.next() {
            Some(later) if links.is_inside(later)? => Some(later),
            _ => None,
        };
        if after.next().is_some() {
            return Err(Broken::Branch.into());
        }
    }
    match visited == nodes.len() {
        true => Ok(()),
        false => Err(Broken::Incomplete.into()),
    }
}
