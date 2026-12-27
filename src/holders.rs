//! Which owners hold a value, by attribute.
use crate::owners::Owners;
use std::{borrow::Borrow, collections::HashMap, hash::Hash};

/// An index from an attribute and a value to its owners, in owner order.
///
/// It holds no attributes itself. Whoever stores them reports each change, and
/// taking a change back restores the index exactly: nothing remains of a value
/// that nobody holds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Holders<A: Eq + Hash, V: Eq + Hash, O: Ord>(HashMap<A, HashMap<V, Owners<O>>>);
impl<A: Eq + Hash, V: Eq + Hash, O: Ord> Default for Holders<A, V, O> {
    fn default() -> Self {
        Self(HashMap::new())
    }
}
impl<A: Eq + Hash, V: Eq + Hash, O: Ord + Copy> Holders<A, V, O> {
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
}
#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    struct Random(u64);
    impl Random {
        fn next(&mut self, below: u64) -> u64 {
            let next = self.0.wrapping_mul(6364136223846793005);
            self.0 = next.wrapping_add(1442695040888963407);
            (self.0 >> 33) % below
        }
    }
    #[test]
    fn holders_match_a_plain_list_and_every_change_can_be_undone() {
        for seed in 0..100 {
            let mut r = Random(seed);
            let mut index = Holders::default();
            let mut held: BTreeSet<(u64, u64, u64)> = BTreeSet::new();
            for _ in 0..60 {
                let before = index.clone();
                let (attribute, value, owner) = (r.next(3), r.next(4), r.next(6));
                if r.next(2) == 0 {
                    let is_new = held.insert((attribute, value, owner));
                    assert_eq!(index.insert(attribute, value, owner), is_new);
                    if is_new && r.next(2) == 0 {
                        assert!(index.remove(&attribute, &value, owner));
                        held.remove(&(attribute, value, owner));
                        assert_eq!(index, before);
                    }
                } else {
                    let was_held = held.remove(&(attribute, value, owner));
                    assert_eq!(index.remove(&attribute, &value, owner), was_held);
                    if was_held && r.next(2) == 0 {
                        assert!(index.insert(attribute, value, owner));
                        held.insert((attribute, value, owner));
                        assert_eq!(index, before);
                    }
                }
                for attribute in 0..3 {
                    for value in 0..4 {
                        let all = held.iter().filter(|h| (h.0, h.1) == (attribute, value));
                        let all: Vec<_> = all.map(|h| h.2).collect();
                        assert_eq!(index.of(&attribute, &value).collect::<Vec<_>>(), all);
                    }
                }
                assert_eq!(index.0.is_empty(), held.is_empty());
            }
        }
    }
}
