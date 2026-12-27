//! Both directions of the uses between nodes, changed together.
//!
//! [`Outgoing`] keeps the uses of an owner and [`Incoming`] those of a target.
//! An application that needs both has to keep them in step in every place that
//! writes: when a use is added, replaced or removed, when that is taken back,
//! and when a temporary region is closed. [`Linked`] does it in one place.
//!
//! Nodes are numbered by position. Whatever else belongs to a node stays with
//! the application, under the same number.
//!
//! ```
//! use knotrail::{compact::keep, linked::{Link, Linked, Related}};
//!
//! #[derive(Clone, Copy, Debug, PartialEq)]
//! struct Wire { colour: u8, to: usize }
//! impl Related for Wire {
//!     type Kind = u8;
//!     fn kind(&self) -> u8 { self.colour }
//! }
//! impl Link for Wire {
//!     fn target(&self) -> usize { self.to }
//!     fn set_target(&mut self, to: usize) { self.to = to }
//! }
//!
//! let mut wires = Linked::default();
//! let lamp = wires.add();
//! // Temporary nodes. Only the last one is to stay.
//! let start = wires.len();
//! let (tried, chosen) = (wires.add(), wires.add());
//! wires.link(tried, Wire { colour: 1, to: lamp })?;
//! let change = wires.link(chosen, Wire { colour: 1, to: lamp })?;
//! wires.undo(change);
//! wires.link(chosen, Wire { colour: 2, to: lamp })?;
//!
//! let new = keep(start..wires.len(), &[chosen], |node, reach| wires.reaches(node, reach))?;
//! wires.close(&new)?;
//! assert_eq!(wires.len(), 2);
//! assert!(wires.incoming(lamp).unwrap().sources(2).eq([1]));
//! assert_eq!(wires.incoming(lamp).unwrap().sources(1).len(), 0);
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
use crate::compact::Renumbering;
use std::{error, fmt};

pub use crate::{
    incident::Incoming,
    outgoing::{Outgoing, Related},
};

/// A use that knows which node it leads to.
pub trait Link: Related + Copy {
    /// The node it leads to. It must depend only on the use.
    fn target(&self) -> usize;
    /// Lead to another node instead. Nothing else may change.
    fn set_target(&mut self, target: usize);
}
/// Why nothing was changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Refused {
    /// There is no node with this number.
    NoNode(usize),
    /// The node has no use in this slot.
    NoSlot(usize),
    /// The new numbers were not made for the nodes that are there now.
    OtherNodes,
    /// A node that stays has a use that leads to this one, which does not.
    Needed(usize),
    /// A node before the region has a use that leads to this one inside.
    Held(usize),
}
impl fmt::Display for Refused {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoNode(node) => write!(f, "there is no node {node}"),
            Self::NoSlot(slot) => write!(f, "there is no use in slot {slot}"),
            Self::OtherNodes => f.write_str("the new numbers are for other nodes"),
            Self::Needed(node) => write!(f, "node {node} is released but still needed"),
            Self::Held(node) => write!(f, "node {node} is used from outside the region"),
        }
    }
}
impl error::Error for Refused {}
/// One change of the uses of a node, for [`Linked::undo`]. Drop it if the change
/// is to stay.
#[derive(Clone, Debug, PartialEq)]
pub struct Change<E>(Kept<E>);
#[derive(Clone, Debug, PartialEq)]
enum Kept<E> {
    Linked(usize),
    Replaced {
        from: usize,
        slot: usize,
        old: E,
        /// Rank among the uses of the old target, unless that is unaffected.
        rank: Option<usize>,
    },
    Unlinked(usize, Vec<Removed<E>>),
}
#[derive(Clone, Debug, PartialEq)]
struct Removed<E> {
    /// How many remaining uses of the owner come before it.
    before: usize,
    old: E,
    rank: usize,
}
impl<E> Change<E> {
    /// How many uses it added, replaced or removed.
    pub fn uses(&self) -> usize {
        match &self.0 {
            Kept::Linked(_) | Kept::Replaced { .. } => 1,
            Kept::Unlinked(_, removed) => removed.len(),
        }
    }
    /// The uses that it replaced or removed, as they were and in slot order, so
    /// that an application can report them to what rests on them.
    pub fn old(&self) -> impl Iterator<Item = &E> + '_ {
        let (replaced, removed) = match &self.0 {
            Kept::Linked(_) => (None, &[][..]),
            Kept::Replaced { old, .. } => (Some(old), &[][..]),
            Kept::Unlinked(_, removed) => (None, &removed[..]),
        };
        replaced
            .into_iter()
            .chain(removed.iter().map(|each| &each.old))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Node<E: Related> {
    outgoing: Outgoing<E>,
    incoming: Incoming<E::Kind, usize>,
}
/// Nodes with their uses in slot order and in order of arrival. Equal uses stay
/// separate.
#[derive(Clone, PartialEq, Eq)]
pub struct Linked<E: Related> {
    nodes: Vec<Node<E>>,
}
impl<E: Related + fmt::Debug> fmt::Debug for Linked<E>
where
    E::Kind: fmt::Debug,
{
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_list().entries(&self.nodes).finish()
    }
}
impl<E: Related> Default for Linked<E> {
    fn default() -> Self {
        Self { nodes: vec![] }
    }
}
impl<E: Link> Linked<E> {
    /// How many nodes there are.
    pub fn len(&self) -> usize {
        self.nodes.len()
    }
    /// Whether there are no nodes.
    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty()
    }
    /// Add a node without uses and return its number.
    pub fn add(&mut self) -> usize {
        self.nodes.push(Node {
            outgoing: Outgoing::EMPTY,
            incoming: Incoming::EMPTY,
        });
        self.nodes.len() - 1
    }
    /// Take the newest nodes back until this many are left. Take back their
    /// uses first.
    ///
    /// Panics before it changes anything if one of them still has a use in
    /// either direction.
    pub fn truncate(&mut self, nodes: usize) {
        let mut newest = self.nodes.iter().skip(nodes);
        let is_free = |n: &Node<E>| n.outgoing.as_slice().is_empty() && n.incoming.is_empty();
        assert!(newest.all(is_free), "a node still has uses");
        self.nodes.truncate(nodes);
    }
    /// The uses of a node in slot order, or None without such a node.
    pub fn outgoing(&self, node: usize) -> Option<&Outgoing<E>> {
        self.nodes.get(node).map(|node| &node.outgoing)
    }
    /// The uses that lead to a node in order of arrival, or None without such
    /// a node.
    pub fn incoming(&self, node: usize) -> Option<&Incoming<E::Kind, usize>> {
        self.nodes.get(node).map(|node| &node.incoming)
    }
    /// Report where the uses of a node lead, in slot order and with repeats, as
    /// [`compact::keep`](crate::compact::keep) asks for it. An unknown node
    /// has no uses.
    pub fn reaches(&self, node: usize, reach: &mut dyn FnMut(usize)) {
        let uses = self.outgoing(node).map_or(&[][..], Outgoing::as_slice);
        uses.iter().for_each(|each| reach(each.target()));
    }
    fn expect(&self, node: usize) -> Result<(), Refused> {
        match node < self.nodes.len() {
            true => Ok(()),
            false => Err(Refused::NoNode(node)),
        }
    }
    /// Append a use to those of a node. It arrives last at its target.
    pub fn link(&mut self, from: usize, new: E) -> Result<Change<E>, Refused> {
        self.expect(from)?;
        self.expect(new.target())?;
        self.nodes[from].outgoing.push(new);
        self.nodes[new.target()].incoming.push((new.kind(), from));
        Ok(Change(Kept::Linked(from)))
    }
    /// Put another use into a slot.
    ///
    /// With the same target it keeps its place there, even if the relationship
    /// is another one. With another target it arrives last. Among several uses
    /// of one relationship between the same two nodes, the one that arrived
    /// first gives up its place.
    pub fn replace(&mut self, from: usize, slot: usize, new: E) -> Result<Change<E>, Refused> {
        self.expect(from)?;
        self.expect(new.target())?;
        let slots = self.nodes[from].outgoing.as_slice();
        let old = *slots.get(slot).ok_or(Refused::NoSlot(slot))?;
        let has_moved = old.target() != new.target();
        let rank = (has_moved || old.kind() != new.kind()).then(|| {
            let rank = self.leave(from, &old);
            match has_moved {
                true => self.nodes[new.target()].incoming.push((new.kind(), from)),
                false => self.nodes[new.target()]
                    .incoming
                    .restore(new.kind(), from, rank),
            }
            rank
        });
        let replaced = self.nodes[from].outgoing.replace(slot, new);
        debug_assert!(replaced.is_ok());
        Ok(Change(Kept::Replaced {
            from,
            slot,
            old,
            rank,
        }))
    }
    /// Remove every use of one relationship from a node. There may be none.
    pub fn unlink(&mut self, from: usize, kind: E::Kind) -> Result<Change<E>, Refused> {
        self.expect(from)?;
        let mut removed = Vec::with_capacity(self.nodes[from].outgoing.slots(kind).len());
        self.nodes[from].outgoing.remove(kind, |before, old| {
            removed.push(Removed {
                before,
                old,
                rank: 0,
            });
        });
        for each in &mut removed {
            each.rank = self.leave(from, &each.old);
        }
        Ok(Change(Kept::Unlinked(from, removed)))
    }
    /// Take a use from its target and return the rank it had there.
    fn leave(&mut self, from: usize, old: &E) -> usize {
        let incoming = &mut self.nodes[old.target()].incoming;
        let rank = incoming.revise(old.kind(), from, None);
        rank.expect("both directions hold every use")
    }
    /// Take back the latest change that is still in place, exactly. Returns how
    /// many uses that affected.
    ///
    /// With any other change this panics or leaves the uses in an order that
    /// they never had.
    pub fn undo(&mut self, change: Change<E>) -> usize {
        let uses = change.uses();
        match change.0 {
            Kept::Linked(from) => {
                let last = self.nodes[from].outgoing.pop().expect("the use is there");
                let incoming = &mut self.nodes[last.target()].incoming;
                incoming.undo_append(last.kind(), from);
            }
            Kept::Replaced {
                from,
                slot,
                old,
                rank,
            } => {
                let replaced = self.nodes[from].outgoing.replace(slot, old);
                let Ok(new) = replaced else {
                    panic!("the slot is there")
                };
                if let Some(rank) = rank {
                    let incoming = &mut self.nodes[new.target()].incoming;
                    match old.target() == new.target() {
                        true => {
                            let taken = incoming.take(new.kind(), rank);
                            assert!(taken == Some(from), "the use is in its place");
                        }
                        false => incoming.undo_append(new.kind(), from),
                    }
                    let incoming = &mut self.nodes[old.target()].incoming;
                    incoming.restore(old.kind(), from, rank);
                }
            }
            Kept::Unlinked(from, removed) => {
                let uses = removed.iter().map(|each| (each.before, each.old));
                self.nodes[from].outgoing.restore(uses);
                for Removed { old, rank, .. } in removed.iter().rev() {
                    let incoming = &mut self.nodes[old.target()].incoming;
                    incoming.restore(old.kind(), from, *rank);
                }
            }
        }
        uses
    }
    /// Whether [`close`](Self::close) would accept these numbers. With it an
    /// application can ask everything that belongs to its nodes before it
    /// changes any of it. Looks at every use from or to a node of the region.
    pub fn can_close(&self, new: &Renumbering) -> Result<(), Refused> {
        let region = new.range();
        if region.end != self.nodes.len() {
            return Err(Refused::OtherNodes);
        }
        let start = region.start;
        for node in region {
            let Node { outgoing, incoming } = &self.nodes[node];
            if incoming.any(|_, from| from < start) {
                return Err(Refused::Held(node));
            }
            let mut targets = outgoing.as_slice().iter().map(E::target);
            if new.get(node).is_some() {
                if let Some(released) = targets.find(|to| new.get(*to).is_none()) {
                    return Err(Refused::Needed(released));
                }
            }
        }
        Ok(())
    }
    /// Close a temporary region: release the nodes without a new number and
    /// move the others together. Regions can be nested if the innermost, whose
    /// nodes are the newest, is closed first.
    ///
    /// Slots keep their order. **At every target the uses by nodes of the
    /// region arrive again**, after all others, by the new number of their owner
    /// and then by slot. So the order does not depend on what was tried in
    /// between.
    ///
    /// This looks once at every use in the region, and at all that lead to a
    /// node which the region uses. It cannot be taken back, but a refusal
    /// changes nothing.
    pub fn close(&mut self, new: &Renumbering) -> Result<(), Refused> {
        self.can_close(new)?;
        let start = new.range().start;
        let closed = self.nodes.split_off(start);
        let uses = closed.iter().flat_map(|node| node.outgoing.as_slice());
        let mut used: Vec<_> = uses.map(E::target).filter(|to| *to < start).collect();
        used.sort_unstable();
        used.dedup();
        for to in used {
            let incoming = &mut self.nodes[to].incoming;
            incoming.remove_where(|_, from| from >= start);
        }
        for (node, Node { mut outgoing, .. }) in (start..).zip(closed) {
            if new.get(node).is_some() {
                outgoing.update(|each| {
                    let target = new.get(each.target());
                    each.set_target(target.expect("checked above"));
                });
                let incoming = Incoming::EMPTY;
                self.nodes.push(Node { outgoing, incoming });
            }
        }
        // Only now, because a use can lead to a later node.
        for from in start..self.nodes.len() {
            for slot in 0..self.nodes[from].outgoing.as_slice().len() {
                let each = self.nodes[from].outgoing.as_slice()[slot];
                self.nodes[each.target()].incoming.push((each.kind(), from));
            }
        }
        Ok(())
    }
}
