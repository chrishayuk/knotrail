//! The owners of one value, in as little space as their number allows.
use std::{
    collections::{btree_set, BTreeSet},
    slice,
};

/// More owners than this move into a tree. Up to here moving some along in a
/// list costs less than a tree does, in time and in space.
const FEW: usize = 64;
/// Initial list capacity matches one tree node.
const SOME: usize = 11;

/// The first two owners fit inline. Larger sets iterate in the same order.
#[derive(Clone, Debug)]
pub(crate) enum Owners<O> {
    One(O),
    Pair([O; 2]),
    /// In ascending order.
    Few(Vec<O>),
    /// In a box, so that the common forms stay as small as a list.
    #[allow(clippy::box_collection)]
    Many(Box<BTreeSet<O>>),
}
impl<O> Default for Owners<O> {
    fn default() -> Self {
        Self::Few(vec![])
    }
}
/// How a set is stored depends on its past, so compare what is in it.
impl<O: Ord> PartialEq for Owners<O> {
    fn eq(&self, other: &Self) -> bool {
        self.iter().eq(other.iter())
    }
}
impl<O: Ord> Eq for Owners<O> {}

impl<O> Owners<O> {
    pub fn iter(&self) -> Iter<'_, O> {
        match self {
            Self::One(one) => Iter::List(slice::from_ref(one).iter()),
            Self::Pair(pair) => Iter::List(pair.iter()),
            Self::Few(few) => Iter::List(few.iter()),
            Self::Many(many) => Iter::Tree(many.iter()),
        }
    }
    pub fn is_empty(&self) -> bool {
        matches!(self, Self::Few(few) if few.is_empty())
    }
}
impl<O: Ord + Copy> Owners<O> {
    /// Returns whether the owner is new.
    pub fn insert(&mut self, owner: O) -> bool {
        match self {
            Self::One(one) if *one == owner => return false,
            Self::One(one) => {
                let one = *one;
                *self = Self::Pair([one.min(owner), one.max(owner)]);
            }
            Self::Pair(pair) => {
                let Err(at) = pair.binary_search(&owner) else {
                    return false;
                };
                let mut few = Vec::with_capacity(SOME);
                few.extend_from_slice(pair);
                few.insert(at, owner);
                *self = Self::Few(few);
            }
            Self::Few(few) if few.is_empty() => *self = Self::One(owner),
            Self::Few(few) => {
                let Err(at) = few.binary_search(&owner) else {
                    return false;
                };
                if few.len() < FEW {
                    few.insert(at, owner);
                } else {
                    let mut many: BTreeSet<O> = std::mem::take(few).into_iter().collect();
                    many.insert(owner);
                    *self = Self::Many(Box::new(many));
                }
            }
            Self::Many(many) => return many.insert(owner),
        }
        true
    }
    /// Returns whether the owner was there.
    pub fn remove(&mut self, owner: O) -> bool {
        match self {
            Self::One(one) if *one == owner => *self = Self::default(),
            Self::One(_) => return false,
            Self::Pair([a, b]) => {
                if owner == *a {
                    *self = Self::One(*b);
                } else if owner == *b {
                    *self = Self::One(*a);
                } else {
                    return false;
                }
            }
            Self::Few(few) => {
                let Ok(at) = few.binary_search(&owner) else {
                    return false;
                };
                few.remove(at);
                // Keep a list at two after a spill to avoid reallocating
                // on every oscillation across the inline boundary.
                if few.len() == 1 {
                    *self = Self::One(few[0]);
                } else if (few.len() <= few.capacity() / 2 || few.len() == SOME)
                    && few.capacity() > SOME
                {
                    few.shrink_to(if few.len() <= SOME {
                        SOME
                    } else {
                        few.len() + few.len() / 4
                    });
                }
            }
            Self::Many(many) => {
                if !many.remove(&owner) {
                    return false;
                }
                // Well below the limit, so that one owner who comes and goes
                // does not move all others each time.
                if many.len() <= FEW / 2 {
                    *self = Self::Few(many.iter().copied().collect());
                }
            }
        }
        true
    }
}
/// Owners in ascending order.
#[derive(Clone)]
pub(crate) enum Iter<'a, O> {
    List(slice::Iter<'a, O>),
    Tree(btree_set::Iter<'a, O>),
}
impl<'a, O> Iterator for Iter<'a, O> {
    type Item = &'a O;
    fn next(&mut self) -> Option<&'a O> {
        match self {
            Self::List(owners) => owners.next(),
            Self::Tree(owners) => owners.next(),
        }
    }
    fn size_hint(&self) -> (usize, Option<usize>) {
        match self {
            Self::List(owners) => owners.size_hint(),
            Self::Tree(owners) => owners.size_hint(),
        }
    }
    /// Decides once how they are stored, not for each of them.
    fn fold<T, F: FnMut(T, &'a O) -> T>(self, start: T, join: F) -> T {
        match self {
            Self::List(owners) => owners.fold(start, join),
            Self::Tree(owners) => owners.fold(start, join),
        }
    }
}
impl<O> ExactSizeIterator for Iter<'_, O> {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn owners_match_a_plain_set_at_every_size() {
        let mut x = 1u64;
        let mut largest = 0;
        for range in [2, 5, 40, 90, 400] {
            let (mut owners, mut plain) = (Owners::default(), BTreeSet::new());
            for step in 0..6000 {
                x = x
                    .wrapping_mul(6364136223846793005)
                    .wrapping_add(1442695040888963407);
                let owner = (x >> 40) % range;
                // Grow for a while, then shrink, so that every form recurs.
                let grows = (step / 1000) % 2 == 0;
                match (x >> 33).is_multiple_of(4) != grows {
                    true => assert_eq!(owners.insert(owner), plain.insert(owner)),
                    false => assert_eq!(owners.remove(owner), plain.remove(&owner)),
                }
                assert!(owners.iter().eq(plain.iter()));
                assert_eq!(owners.iter().len(), plain.len());
                assert_eq!(owners.iter().sum::<u64>(), plain.iter().sum());
                assert_eq!(owners.is_empty(), plain.is_empty());
                let mut fresh = Owners::default();
                plain.iter().for_each(|owner| _ = fresh.insert(*owner));
                assert_eq!(owners, fresh);
                largest = largest.max(plain.len());
            }
        }
        assert!(largest > 2 * FEW);
    }
    #[test]
    fn a_set_takes_no_more_room_than_a_tree_would() {
        let size = size_of::<Owners<usize>>();
        assert!(size <= size_of::<BTreeSet<usize>>(), "{size}");
    }
}
