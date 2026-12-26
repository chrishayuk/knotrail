//! Which owners hold a value, by attribute.
use crate::owners::Owners;
use std::{borrow::Borrow, collections::HashMap, hash::Hash};

/// An index from an attribute and a value to its owners, in owner order.
///
/// It holds no attributes itself. Whoever stores them reports each change, and
/// taking a change back restores the index exactly: nothing remains of a value
/// that nobody holds.
///
/// ```
/// use knotrail::holders::Holders;
/// let mut colours = Holders::new();
/// colours.insert("paint", "red", 7);
/// colours.insert("paint", "red", 3);
/// assert_eq!(colours.of(&"paint", "red").collect::<Vec<_>>(), [3, 7]);
/// colours.remove(&"paint", "red", 7);
/// assert_eq!(colours.of(&"paint", "red").collect::<Vec<_>>(), [3]);
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Holders<A: Eq + Hash, V: Eq + Hash, O: Ord>(HashMap<A, HashMap<V, Owners<O>>>);
impl<A: Eq + Hash, V: Eq + Hash, O: Ord> Default for Holders<A, V, O> {
    fn default() -> Self {
        Self(HashMap::new())
    }
}
impl<A: Eq + Hash, V: Eq + Hash, O: Ord + Copy> Holders<A, V, O> {
    /// An index of nothing.
    pub fn new() -> Self {
        Self::default()
    }
    /// The owner now holds this value. Returns whether that is news. A value
    /// it held before under the same attribute has to be removed separately.
    pub fn insert(&mut self, attribute: A, value: V, owner: O) -> bool {
        let values = self.0.entry(attribute).or_default();
        values.entry(value).or_default().insert(owner)
    }
    /// The owner no longer holds this value. Returns whether it did.
    pub fn remove<Q>(&mut self, attribute: &A, value: &Q, owner: O) -> bool
    where
        V: Borrow<Q>,
        Q: Eq + Hash + ?Sized,
    {
        let Some(values) = self.0.get_mut(attribute) else {
            return false;
        };
        let Some(owners) = values.get_mut(value) else {
            return false;
        };
        let was_held = owners.remove(owner);
        if owners.is_empty() {
            values.remove(value);
        }
        if values.is_empty() {
            self.0.remove(attribute);
        }
        was_held
    }
    /// Owners of exactly this value, in order. Nothing is copied, and owners
    /// that are not asked for are not looked at.
    pub fn of<Q>(&self, attribute: &A, value: &Q) -> impl Iterator<Item = O> + use<'_, A, V, O, Q>
    where
        V: Borrow<Q>,
        Q: Eq + Hash + ?Sized,
    {
        let owners = self.0.get(attribute).and_then(|values| values.get(value));
        owners.into_iter().flat_map(Owners::iter).copied()
    }
    /// Whether nobody holds anything.
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}
