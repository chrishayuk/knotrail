//! Which owners hold a value, with values in the order of their arrival.
//!
//! [`Holders`](crate::holders::Holders) forgets a value that nobody holds. Here
//! a value keeps its place until it is [released](Postings::release), because
//! the order can matter to the application: a sum of scores depends on it in
//! the last bits.
//!
//! ```
//! use knotrail::postings::Postings;
//!
//! let mut words = Postings::new();
//! words.insert("tide", 4);
//! words.insert("boat", 2);
//! words.insert("tide", 1);
//! // Nobody holds it for a while.
//! words.remove("tide", 1);
//! words.remove("tide", 4);
//! words.insert("tide", 9);
//!
//! let all: Vec<_> = words.iter().map(|p| (*p.value, p.owners().collect())).collect();
//! assert_eq!(all, [("tide", vec![9]), ("boat", vec![2])]);
//! ```
use std::{
    borrow::Borrow,
    collections::{hash_map::Entry, BTreeSet, HashMap},
    hash::Hash,
};

/// Values and their owners. It holds no weights or attributes itself, so
/// whoever stores those reports each change.
#[derive(Clone, Debug)]
pub struct Postings<V: Eq + Hash, O: Ord> {
    values: HashMap<V, Bucket<O>>,
    /// Places given out so far. None is given twice.
    places: u64,
}
/// Read-only access to one value’s arrival position and current owners.
#[derive(Clone, Debug)]
pub struct Bucket<O: Ord> {
    place: u64,
    owners: BTreeSet<O>,
}
impl<O: Ord> Bucket<O> {
    /// Arrival order within the index. Places may have gaps.
    pub fn place(&self) -> u64 {
        self.place
    }

    /// Owners in order, empty if the value still has a place but no owners.
    pub fn owners(&self) -> impl ExactSizeIterator<Item = O> + '_
    where
        O: Copy,
    {
        self.owners.iter().copied()
    }
}
/// One value.
#[derive(Clone, Copy, Debug)]
pub struct Posting<'a, V, O: Ord> {
    /// The value.
    pub value: &'a V,
    /// Orders values by arrival. It says nothing else, and gaps are normal.
    pub place: u64,
    owners: &'a BTreeSet<O>,
}
impl<'a, V, O: Ord + Copy> Posting<'a, V, O> {
    /// Its owners, in their own order. There may be none.
    pub fn owners(&self) -> impl ExactSizeIterator<Item = O> + use<'a, V, O> {
        self.owners.iter().copied()
    }
}
impl<V: Eq + Hash, O: Ord> Default for Postings<V, O> {
    fn default() -> Self {
        Self {
            values: HashMap::new(),
            places: 0,
        }
    }
}
impl<V: Eq + Hash, O: Ord + Copy> Postings<V, O> {
    /// No values yet.
    pub fn new() -> Self {
        Self::default()
    }
    /// Reserve room for at least `additional` new distinct values. Existing
    /// places, including empty ones, stay unchanged. Owner sets grow separately.
    /// The table may allocate extra capacity. Panics on capacity overflow.
    /// Use [`Self::try_reserve`] for fallible admission.
    pub fn reserve(&mut self, additional: usize) {
        self.values.reserve(additional);
    }

    /// Like [`Self::reserve`], returning an error on capacity overflow or
    /// allocation failure without losing existing entries.
    pub fn try_reserve(
        &mut self,
        additional: usize,
    ) -> Result<(), std::collections::TryReserveError> {
        self.values.try_reserve(additional)
    }

    /// The owner now holds this value. A value without a place gets the last
    /// one. Returns whether the owner is new to it.
    pub fn insert(&mut self, value: V, owner: O) -> bool {
        let held = self.values.entry(value).or_insert_with(|| {
            self.places += 1;
            Bucket {
                place: self.places,
                owners: BTreeSet::new(),
            }
        });
        held.owners.insert(owner)
    }
    /// The owner no longer holds this value, which keeps its place. Returns
    /// whether the owner held it.
    pub fn remove<Q>(&mut self, value: &Q, owner: O) -> bool
    where
        V: Borrow<Q>,
        Q: Eq + Hash + ?Sized,
    {
        let held = self.values.get_mut(value);
        held.is_some_and(|held| held.owners.remove(&owner))
    }
    /// Remove an owner and release the value if this removes its last owner.
    /// Returns true exactly when the owner was present. A miss leaves even
    /// an already empty bucket in place. Uses one map entry lookup.
    ///
    /// Use [`Self::remove`] to retain the arrival position for later reuse.
    pub fn remove_and_release(&mut self, value: V, owner: O) -> bool {
        let Entry::Occupied(mut entry) = self.values.entry(value) else {
            return false;
        };
        let owners = &mut entry.get_mut().owners;
        if !owners.remove(&owner) {
            return false;
        }
        if owners.is_empty() {
            entry.remove();
        }
        true
    }

    /// Give up the place of a value that nobody holds. If it comes back, it is
    /// last. Returns whether that happened.
    pub fn release<Q>(&mut self, value: &Q) -> bool
    where
        V: Borrow<Q>,
        Q: Eq + Hash + ?Sized,
    {
        let is_unheld = |held: &Bucket<O>| held.owners.is_empty();
        self.values.get(value).is_some_and(is_unheld) && self.values.remove(value).is_some()
    }
    /// Borrow just the position and owners in one lookup. Keep the returned
    /// reference beside a caller-owned input to sort hits without looking up
    /// the same key again. A released or unknown key returns `None`.
    pub fn bucket<Q>(&self, value: &Q) -> Option<&Bucket<O>>
    where
        V: Borrow<Q>,
        Q: Eq + Hash + ?Sized,
    {
        self.values.get(value)
    }

    /// A value that has a place. Other values are not looked at.
    pub fn get<Q>(&self, value: &Q) -> Option<Posting<'_, V, O>>
    where
        V: Borrow<Q>,
        Q: Eq + Hash + ?Sized,
    {
        let (value, held) = self.values.get_key_value(value)?;
        Some(Posting {
            value,
            place: held.place,
            owners: &held.owners,
        })
    }
    /// All values in the order of their places, which sorts them.
    pub fn iter(&self) -> impl ExactSizeIterator<Item = Posting<'_, V, O>> {
        let values = self.values.iter();
        let mut all: Vec<_> = values
            .map(|(value, held)| Posting {
                value,
                place: held.place,
                owners: &held.owners,
            })
            .collect();
        all.sort_unstable_by_key(|posting| posting.place);
        all.into_iter()
    }
    /// How many values have a place.
    pub fn len(&self) -> usize {
        self.values.len()
    }
    /// Whether no value has a place.
    pub fn is_empty(&self) -> bool {
        self.values.is_empty()
    }
}
