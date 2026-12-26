//! Values that nodes hold by attribute, with an index from a value to its
//! holders, changed together.
//!
//! [`Holders`] finds the nodes that hold a value but keeps no values for a
//! node. [`Attributes`] keeps both sides in step when a value is set, replaced
//! or cleared, when that is taken back, and when a temporary region is closed. A
//! value can refer to a node. [`Refers`] says which values do.
//!
//! Nodes are numbered by position, as in [`Linked`](crate::linked::Linked).
//!
//! ```
//! use knotrail::attributes::Attributes;
//!
//! let mut parts = Attributes::<&str, u32>::new();
//! let (door, wheel) = (parts.add(), parts.add());
//! parts.set(door, "colour", 7)?;
//! let change = parts.set(wheel, "colour", 7)?;
//! assert!(parts.holders(&"colour", &7).eq([door, wheel]));
//! parts.undo(change);
//! assert!(parts.holders(&"colour", &7).eq([door]));
//! assert_eq!(parts.get(wheel, &"colour"), None);
//! # Ok::<(), knotrail::linked::Refused>(())
//! ```
use crate::{compact::Renumbering, holders::Holders, linked::Refused};
use std::{collections::BTreeMap, fmt, hash::Hash, marker::PhantomData};

/// Which values refer to a node.
///
/// It is separate from the value, so that an application can decide this for a
/// type from somewhere else.
pub trait Refers<V> {
    /// The node that this value refers to. It must depend only on the value.
    fn node(value: &V) -> Option<usize>;
    /// Refer to another node instead. Only called if there is one.
    fn set_node(value: &mut V, node: usize);
}
/// No value refers to a node.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Plain;
impl<V> Refers<V> for Plain {
    fn node(_: &V) -> Option<usize> {
        None
    }
    fn set_node(_: &mut V, _: usize) {}
}
/// One change of an attribute, for [`Attributes::undo`]. Drop it if the change
/// is to stay.
#[derive(Clone, Debug, PartialEq)]
pub struct Change<A, V> {
    node: usize,
    attribute: A,
    old: Option<V>,
    /// Where the attribute is, or was, among those of the node.
    place: usize,
}
impl<A, V> Change<A, V> {
    /// The value that was there before.
    pub fn old(&self) -> Option<&V> {
        self.old.as_ref()
    }
}

/// Nodes with at most one value for each attribute, in the order in which the
/// attributes arrived.
///
/// A node looks through its attributes one after the other, which suits nodes
/// with a few of them.
pub struct Attributes<A: Eq + Hash, V: Eq + Hash, R = Plain> {
    nodes: Vec<Vec<(A, V)>>,
    holders: Holders<A, V, usize>,
    /// How many values of one node (second) refer to a later one (first).
    ahead: BTreeMap<(usize, usize), usize>,
    refers: PhantomData<fn() -> R>,
}
impl<A: Eq + Hash + Clone, V: Eq + Hash + Clone, R> Clone for Attributes<A, V, R> {
    fn clone(&self) -> Self {
        Self {
            nodes: self.nodes.clone(),
            holders: self.holders.clone(),
            ahead: self.ahead.clone(),
            refers: PhantomData,
        }
    }
}
impl<A: Eq + Hash, V: Eq + Hash, R> PartialEq for Attributes<A, V, R> {
    fn eq(&self, other: &Self) -> bool {
        (&self.nodes, &self.holders, &self.ahead) == (&other.nodes, &other.holders, &other.ahead)
    }
}
impl<A: Eq + Hash, V: Eq + Hash, R> Eq for Attributes<A, V, R> {}
impl<A: Eq + Hash + fmt::Debug, V: Eq + Hash + fmt::Debug, R> fmt::Debug for Attributes<A, V, R> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_list().entries(&self.nodes).finish()
    }
}
impl<A: Eq + Hash, V: Eq + Hash, R> Default for Attributes<A, V, R> {
    fn default() -> Self {
        Self {
            nodes: vec![],
            holders: Holders::default(),
            ahead: BTreeMap::new(),
            refers: PhantomData,
        }
    }
}
impl<A: Eq + Hash + Clone, V: Eq + Hash + Clone, R: Refers<V>> Attributes<A, V, R> {
    /// No nodes yet.
    pub fn new() -> Self {
        Self::default()
    }
    /// How many nodes there are.
    pub fn len(&self) -> usize {
        self.nodes.len()
    }
    /// Whether there are no nodes.
    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty()
    }
    /// Add a node without attributes and return its number.
    pub fn add(&mut self) -> usize {
        self.nodes.push(vec![]);
        self.nodes.len() - 1
    }
    /// Take the newest nodes back until this many are left. Take back their
    /// attributes first.
    ///
    /// Panics before it changes anything if one of them still has an attribute
    /// or an older node refers to it.
    pub fn truncate(&mut self, nodes: usize) {
        let has_none = self.nodes.iter().skip(nodes).all(Vec::is_empty);
        let is_free = self.ahead.range((nodes, 0)..).next().is_none();
        assert!(has_none && is_free, "a node still has or is a value");
        self.nodes.truncate(nodes);
    }
    /// The value of an attribute.
    pub fn get(&self, node: usize, attribute: &A) -> Option<&V> {
        let held = self.nodes.get(node)?;
        held.iter().find(|(a, _)| a == attribute).map(|(_, v)| v)
    }
    /// The attributes of a node in order of arrival. An unknown node has none.
    pub fn of(&self, node: usize) -> &[(A, V)] {
        self.nodes.get(node).map_or(&[], Vec::as_slice)
    }
    /// The nodes that hold exactly this value, in order.
    pub fn holders(
        &self,
        attribute: &A,
        value: &V,
    ) -> impl Iterator<Item = usize> + use<'_, A, V, R> {
        self.holders.of(attribute, value)
    }
    /// Report which nodes the values of a node refer to, with repeats, as
    /// [`compact::keep`](crate::compact::keep) asks for it.
    pub fn reaches(&self, node: usize, reach: &mut dyn FnMut(usize)) {
        let values = self.of(node).iter();
        values.filter_map(|(_, v)| R::node(v)).for_each(reach);
    }
    fn expect(&self, node: usize) -> Result<(), Refused> {
        match node < self.nodes.len() {
            true => Ok(()),
            false => Err(Refused::NoNode(node)),
        }
    }
    /// Give a node a value, in place of the one it may have for this attribute.
    /// A replaced one keeps its place in the order. A value can only refer to a
    /// node that exists.
    pub fn set(&mut self, node: usize, attribute: A, value: V) -> Result<Change<A, V>, Refused> {
        self.expect(node)?;
        R::node(&value).map_or(Ok(()), |to| self.expect(to))?;
        let held = &self.nodes[node];
        let place = held.iter().position(|(a, _)| *a == attribute);
        let place = place.unwrap_or(held.len());
        let old = self.put(node, place, attribute.clone(), Some(value));
        Ok(Change {
            node,
            attribute,
            old,
            place,
        })
    }
    /// Take an attribute from a node. Returns None if it has no such attribute.
    pub fn clear(&mut self, node: usize, attribute: &A) -> Option<Change<A, V>> {
        let place = self.of(node).iter().position(|(a, _)| a == attribute)?;
        let attribute = attribute.clone();
        let old = self.put(node, place, attribute.clone(), None);
        Some(Change {
            node,
            attribute,
            old,
            place,
        })
    }
    /// Take back the latest change that is still in place, exactly.
    ///
    /// With any other change this can panic or leave attributes in an order that
    /// they never had.
    pub fn undo(&mut self, change: Change<A, V>) {
        let Change {
            node,
            attribute,
            old,
            place,
        } = change;
        let held = self.of(node).get(place);
        if held.is_some_and(|(a, _)| *a == attribute) {
            self.put(node, place, attribute, old);
        } else if let Some(old) = old {
            self.enter(node, &attribute, &old);
            self.nodes[node].insert(place, (attribute, old));
        }
    }
    /// Store or remove a value whose place is known and return the old one.
    fn put(&mut self, node: usize, place: usize, attribute: A, new: Option<V>) -> Option<V> {
        let there = self.nodes[node].get(place).map(|(_, v)| v.clone());
        if there == new {
            return there;
        }
        if let Some(old) = &there {
            self.leave(node, &attribute, old);
        }
        if let Some(new) = &new {
            self.enter(node, &attribute, new);
        }
        let held = &mut self.nodes[node];
        match new {
            Some(new) if place < held.len() => held[place].1 = new,
            Some(new) => held.push((attribute, new)),
            None => drop(held.remove(place)),
        }
        there
    }
    fn enter(&mut self, node: usize, attribute: &A, value: &V) {
        self.holders.insert(attribute.clone(), value.clone(), node);
        if let Some(to) = R::node(value).filter(|to| *to > node) {
            *self.ahead.entry((to, node)).or_default() += 1;
        }
    }
    fn leave(&mut self, node: usize, attribute: &A, value: &V) {
        let was_held = self.holders.remove(attribute, value, node);
        debug_assert!(was_held, "the index has every value");
        if let Some(to) = R::node(value).filter(|to| *to > node) {
            let count = self.ahead.get_mut(&(to, node)).expect("it was counted");
            *count -= 1;
            if *count == 0 {
                self.ahead.remove(&(to, node));
            }
        }
    }
    /// Whether [`close`](Self::close) would accept these numbers. With it an
    /// application can ask everything that belongs to its nodes before it
    /// changes any of it.
    pub fn can_close(&self, new: &Renumbering) -> Result<(), Refused> {
        let region = new.range();
        if region.end != self.nodes.len() {
            return Err(Refused::OtherNodes);
        }
        let mut ahead = self.ahead.range((region.start, 0)..);
        if let Some(((to, _), _)) = ahead.find(|((_, from), _)| *from < region.start) {
            return Err(Refused::Held(*to));
        }
        for (node, _) in new.moves() {
            let mut targets = self.nodes[node].iter().filter_map(|(_, v)| R::node(v));
            if let Some(released) = targets.find(|to| new.get(*to).is_none()) {
                return Err(Refused::Needed(released));
            }
        }
        Ok(())
    }
    /// Close a temporary region: release the nodes without a new number and
    /// move the others together, with their attributes in the same order. Values
    /// that refer to a node follow it.
    ///
    /// This looks once at every value in the region. It cannot be taken back,
    /// but a refusal changes nothing.
    pub fn close(&mut self, new: &Renumbering) -> Result<(), Refused> {
        self.can_close(new)?;
        let start = new.range().start;
        let closed = self.nodes.split_off(start);
        // All old numbers go first, since a new one can equal another old one.
        for (node, held) in (start..).zip(&closed) {
            for (attribute, value) in held {
                self.leave(node, attribute, value);
            }
        }
        for (node, mut held) in (start..).zip(closed) {
            let Some(node) = new.get(node) else { continue };
            for (attribute, value) in &mut held {
                if let Some(to) = R::node(value) {
                    R::set_node(value, new.get(to).expect("checked above"));
                }
                self.enter(node, attribute, value);
            }
            self.nodes.push(held);
        }
        Ok(())
    }
}
