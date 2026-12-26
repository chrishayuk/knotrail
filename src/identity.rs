//! Names for nodes that outlive their numbers.
//!
//! A number says where a node is now. It changes when a region is closed, and
//! can be given to another node after a change was taken back. An [`Id`] always
//! means the same node, or none if that is gone.
//!
//! ```
//! use knotrail::{compact::keep, identity::Identities};
//!
//! let mut nodes = Identities::new();
//! let ids: Vec<_> = (0..4).map(|_| nodes.add()).collect();
//! // Only the last node stays of those from 1 on. It becomes node 1.
//! let new = keep(1..4, &[3], |_, _| ())?;
//! nodes.close(&new)?;
//! assert_eq!(nodes.number(ids[3]), Some(1));
//! // Number 2 is given again, but the id is not.
//! let other = nodes.add();
//! assert_eq!((nodes.number(other), nodes.number(ids[2])), (Some(2), None));
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
use crate::{compact::Renumbering, linked::Refused};

/// Means one node of one [`Identities`], also after its number changed.
///
/// Copies that went their own way can give the same id to different nodes. To
/// tell those apart, or nodes of several graphs, keep a name for the graph
/// beside it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Id(u64);
impl Id {
    /// For storage.
    pub fn get(self) -> u64 {
        self.0
    }
    /// What [`get`](Self::get) gave. Any other number may mean no node, or one
    /// that arrives later.
    pub fn from_stored(id: u64) -> Self {
        Self(id)
    }
}

/// The id of each node, by its number.
///
/// It takes eight bytes for each node. Ids are given in ascending order, and
/// neither adding nodes at the end nor closing a region changes that order. So
/// the number of a node is found by binary search, without a table that would
/// have to follow each move.
#[derive(Clone, Debug, Default)]
pub struct Identities {
    ids: Vec<Id>,
    next: u64,
}
/// Compares the nodes that are there, not how many ids were given.
impl PartialEq for Identities {
    fn eq(&self, other: &Self) -> bool {
        self.ids == other.ids
    }
}
impl Eq for Identities {}
impl Identities {
    /// No nodes yet.
    pub fn new() -> Self {
        Self::default()
    }
    /// The nodes that were stored, and how many ids had been
    /// [given](Self::given). Returns None unless the ids ascend and all of them
    /// had been given.
    pub fn from_stored(ids: Vec<Id>, given: u64) -> Option<Self> {
        let ascend = ids.windows(2).all(|pair| pair[0] < pair[1]);
        let were_given = ids.last().is_none_or(|last| last.0 < given);
        (ascend && were_given).then_some(Self { ids, next: given })
    }
    /// How many ids were given so far, also to nodes that are gone. Store it
    /// with the ids, or a gone node's id can be given again.
    pub fn given(&self) -> u64 {
        self.next
    }
    /// The id of each node, in the order of their numbers.
    pub fn as_slice(&self) -> &[Id] {
        &self.ids
    }
    /// How many nodes there are.
    pub fn len(&self) -> usize {
        self.ids.len()
    }
    /// Whether there are no nodes.
    pub fn is_empty(&self) -> bool {
        self.ids.is_empty()
    }
    /// Add a node with the next number and return its id, which is new.
    pub fn add(&mut self) -> Id {
        let id = Id(self.next);
        self.next = self.next.checked_add(1).expect("fewer than 2^64 nodes");
        self.ids.push(id);
        id
    }
    /// The id of the node with this number.
    pub fn id(&self, node: usize) -> Option<Id> {
        self.ids.get(node).copied()
    }
    /// The number that a node has now, or None if it is gone. Takes constant
    /// time as long as no node before it was released.
    pub fn number(&self, id: Id) -> Option<usize> {
        // No node can have a number above its id.
        let most = usize::try_from(id.0).unwrap_or(usize::MAX);
        if self.ids.get(most) == Some(&id) {
            return Some(most);
        }
        let end = most.min(self.ids.len());
        self.ids[..end].binary_search(&id).ok()
    }
    /// Take the newest nodes back until this many are left. Their ids are not
    /// given again.
    pub fn truncate(&mut self, nodes: usize) {
        self.ids.truncate(nodes);
    }
    /// Whether [`close`](Self::close) would accept these numbers.
    pub fn can_close(&self, new: &Renumbering) -> Result<(), Refused> {
        match new.range().end == self.ids.len() {
            true => Ok(()),
            false => Err(Refused::OtherNodes),
        }
    }
    /// Close a temporary region. The nodes that stay keep their ids. A refusal
    /// changes nothing.
    pub fn close(&mut self, new: &Renumbering) -> Result<(), Refused> {
        self.can_close(new)?;
        for (old, new) in new.moves() {
            self.ids[new] = self.ids[old];
        }
        self.ids.truncate(new.range().start + new.kept());
        Ok(())
    }
}
