//! Names for nodes that outlive their numbers.
//!
//! A number says where a node is now. It changes when a region is closed, and
//! can be given to another node after a change was taken back. A [`Handle`] always
//! means the same node, or none if that is gone.
//!
//! ```
//! use knotrail::{compact::keep, identity::Identities};
//!
//! let mut nodes = Identities::new();
//! let handles: Vec<_> = (0..4).map(|_| nodes.add()).collect();
//! // Only the last node stays of those from 1 on. It becomes node 1.
//! let new = keep(1..4, &[3], |_, _| ())?;
//! nodes.close(&new)?;
//! assert_eq!(nodes.number(handles[3]), Some(1));
//! // Number 2 is given again, but the handle is not.
//! let other = nodes.add();
//! assert_eq!((nodes.number(other), nodes.number(handles[2])), (Some(2), None));
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
use crate::{compact::Renumbering, linked::Refused};

/// Means one node of one [`Identities`], also after its number changed.
///
/// Copies that went their own way can give the same handle to different nodes. To
/// tell those apart, or nodes of several graphs, keep a name for the graph
/// beside it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Handle(u64);
impl Handle {
    /// For storage.
    pub fn get(self) -> u64 {
        self.0
    }
    /// What [`get`](Self::get) gave. Any other number may mean no node, or one
    /// that arrives later.
    pub fn from_stored(handle: u64) -> Self {
        Self(handle)
    }
}

/// The handle of each node, by its number.
///
/// It takes eight bytes for each node. Ids are given in ascending order, and
/// neither adding nodes at the end nor closing a region changes that order. So
/// the number of a node is found by binary search, without a table that would
/// have to follow each move.
#[derive(Clone, Debug, Default)]
pub struct Identities {
    handles: Vec<Handle>,
    next: u64,
}
/// Compares the nodes that are there, not how many handles were given.
impl PartialEq for Identities {
    fn eq(&self, other: &Self) -> bool {
        self.handles == other.handles
    }
}
impl Eq for Identities {}
impl Identities {
    /// No nodes yet.
    pub fn new() -> Self {
        Self::default()
    }
    /// The nodes that were stored, and how many handles had been
    /// [given](Self::given). Returns None unless the handles ascend and all of them
    /// had been given.
    pub fn from_stored(handles: Vec<Handle>, given: u64) -> Option<Self> {
        let ascend = handles.windows(2).all(|pair| pair[0] < pair[1]);
        let were_given = handles.last().is_none_or(|last| last.0 < given);
        (ascend && were_given).then_some(Self {
            handles,
            next: given,
        })
    }
    /// How many handles were given so far, also to nodes that are gone. Store it
    /// with the handles, or a gone node's handle can be given again.
    pub fn given(&self) -> u64 {
        self.next
    }
    /// The handle of each node, in the order of their numbers.
    pub fn as_slice(&self) -> &[Handle] {
        &self.handles
    }
    /// How many nodes there are.
    pub fn len(&self) -> usize {
        self.handles.len()
    }
    /// Whether there are no nodes.
    pub fn is_empty(&self) -> bool {
        self.handles.is_empty()
    }
    /// Add a node with the next number and return its handle, which is new.
    pub fn add(&mut self) -> Handle {
        let handle = Handle(self.next);
        self.next = self.next.checked_add(1).expect("fewer than 2^64 nodes");
        self.handles.push(handle);
        handle
    }
    /// The handle of the node with this number.
    pub fn handle(&self, node: usize) -> Option<Handle> {
        self.handles.get(node).copied()
    }
    /// The number that a node has now, or None if it is gone. Takes constant
    /// time as long as no node before it was released.
    pub fn number(&self, handle: Handle) -> Option<usize> {
        // No node can have a number above its handle.
        let most = usize::try_from(handle.0).unwrap_or(usize::MAX);
        if self.handles.get(most) == Some(&handle) {
            return Some(most);
        }
        let end = most.min(self.handles.len());
        self.handles[..end].binary_search(&handle).ok()
    }
    /// Take the newest nodes back until this many are left. Their handles are not
    /// given again.
    pub fn truncate(&mut self, nodes: usize) {
        self.handles.truncate(nodes);
    }
    /// Whether [`close`](Self::close) would accept these numbers.
    pub fn can_close(&self, new: &Renumbering) -> Result<(), Refused> {
        match new.range().end == self.handles.len() {
            true => Ok(()),
            false => Err(Refused::OtherNodes),
        }
    }
    /// Close a temporary region. The nodes that stay keep their handles. A refusal
    /// changes nothing.
    pub fn close(&mut self, new: &Renumbering) -> Result<(), Refused> {
        self.can_close(new)?;
        for (old, new) in new.moves() {
            self.handles[new] = self.handles[old];
        }
        self.handles.truncate(new.range().start + new.kept());
        Ok(())
    }
}
