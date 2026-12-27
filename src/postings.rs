//! Which owners hold a value, with values in the order of their arrival.
//!
//! [`Attributes`](crate::attributes::Attributes) forgets a value that nobody
//! holds. Here a value keeps its place until it is [released](Postings::release), because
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
use crate::owners::Owners;
use std::{
    borrow::Borrow,
    collections::{hash_map::Entry, HashMap},
    hash::Hash,
};

/// Values and their owners. It holds no weights or attributes itself, so
/// whoever stores those reports each change.
///
/// The table of values only points into a list. A table is copied when it
/// grows, with the old and the new one in memory together, so it is kept small.
#[derive(Clone, Debug)]
pub struct Postings<V: Eq + Hash, O: Ord> {
    /// Where the bucket of each value is.
    values: HashMap<V, usize>,
    buckets: Vec<Bucket<O>>,
    /// One-based head of a free list, zero when empty. Each vacant bucket stores the next link in
    /// its unused place field, so releasing a value never grows a vector.
    free: usize,
    /// Places given out so far. None is given twice.
    places: u64,
}
/// Read-only access to one value’s arrival position and current owners.
#[derive(Clone, Debug)]
pub struct Bucket<O: Ord> {
    place: u64,
    owners: Owners<O>,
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
    owners: &'a Owners<O>,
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
            buckets: vec![],
            free: 0,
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
    /// Releasing the last place discards reserved bucket storage.
    /// The table may allocate extra capacity. Panics on capacity overflow.
    /// Use [`Self::try_reserve`] for fallible admission.
    pub fn reserve(&mut self, additional: usize) {
        self.values.reserve(additional);
        self.buckets.reserve(self.missing(additional));
    }

    /// Like [`Self::reserve`], returning an error on capacity overflow or
    /// allocation failure without losing existing entries.
    pub fn try_reserve(
        &mut self,
        additional: usize,
    ) -> Result<(), std::collections::TryReserveError> {
        self.values.try_reserve(additional)?;
        self.buckets.try_reserve(self.missing(additional))
    }
    /// How many buckets that many new values need besides the free ones.
    fn missing(&self, additional: usize) -> usize {
        additional.saturating_sub(self.buckets.len() - self.values.len())
    }

    /// The owner now holds this value. A value without a place gets the last
    /// one. Returns whether the owner is new to it.
    pub fn insert(&mut self, value: V, owner: O) -> bool {
        // Entry may grow a full table even on a hit. An owner update
        // does not require room for a new key.
        if self.values.len() == self.values.capacity() {
            if let Some(at) = self.values.get(&value) {
                return self.buckets[*at].owners.insert(owner);
            }
        }
        let at = *self.values.entry(value).or_insert_with(|| {
            self.places += 1;
            let bucket = Bucket {
                place: self.places,
                owners: Owners::default(),
            };
            if let Some(at) = self.free.checked_sub(1) {
                self.free = self.buckets[at].place as usize;
                self.buckets[at] = bucket;
                at
            } else {
                self.buckets.push(bucket);
                self.buckets.len() - 1
            }
        });
        self.buckets[at].owners.insert(owner)
    }
    /// The owner now holds all of these values. Makes room first for as many
    /// as must be new if no value comes twice.
    pub fn insert_all<I>(&mut self, values: I, owner: O)
    where
        I: IntoIterator<Item = V, IntoIter: ExactSizeIterator>,
    {
        let values = values.into_iter();
        self.reserve(values.len().saturating_sub(self.values.len()));
        for value in values {
            self.insert(value, owner);
        }
    }
    /// The owner no longer holds this value, which keeps its place. Returns
    /// whether the owner held it.
    pub fn remove<Q>(&mut self, value: &Q, owner: O) -> bool
    where
        V: Borrow<Q>,
        Q: Eq + Hash + ?Sized,
    {
        let at = self.values.get(value);
        at.is_some_and(|at| self.buckets[*at].owners.remove(owner))
    }
    /// Remove an owner and release the value if this removes its last owner.
    /// Returns true exactly when the owner was present. A miss leaves even
    /// an already empty bucket in place. Uses one map entry lookup, and one
    /// more while the map is full.
    ///
    /// Use [`Self::remove`] to retain the arrival position for later reuse.
    pub fn remove_and_release(&mut self, value: V, owner: O) -> bool {
        // An entry makes room for itself in a full table even on a miss.
        let is_full = self.values.len() == self.values.capacity();
        if is_full && !self.values.contains_key(&value) {
            return false;
        }
        let Entry::Occupied(entry) = self.values.entry(value) else {
            return false;
        };
        let owners = &mut self.buckets[*entry.get()].owners;
        if !owners.remove(owner) {
            return false;
        }
        if owners.is_empty() {
            let at = entry.remove();
            self.recycle(at);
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
        let is_unheld = self.bucket(value).is_some_and(|b| b.owners.is_empty());
        let freed = is_unheld.then(|| self.values.remove(value)).flatten();
        if let Some(at) = freed {
            self.recycle(at);
        }
        freed.is_some()
    }
    fn recycle(&mut self, at: usize) {
        if self.values.is_empty() {
            // No remaining place needs its slot. Keep the hash table for reuse.
            self.buckets = Vec::new();
            self.free = 0;
            return;
        }
        self.buckets[at].place = self.free as u64;
        self.free = at + 1;
    }
    /// Borrow just the position and owners in one lookup. Keep the returned
    /// reference beside a caller-owned input to sort hits without looking up
    /// the same key again. A released or unknown key returns `None`.
    pub fn bucket<Q>(&self, value: &Q) -> Option<&Bucket<O>>
    where
        V: Borrow<Q>,
        Q: Eq + Hash + ?Sized,
    {
        self.values.get(value).map(|at| &self.buckets[*at])
    }

    /// A value that has a place. Other values are not looked at.
    pub fn get<Q>(&self, value: &Q) -> Option<Posting<'_, V, O>>
    where
        V: Borrow<Q>,
        Q: Eq + Hash + ?Sized,
    {
        let (value, at) = self.values.get_key_value(value)?;
        Some(self.posting(value, *at))
    }
    fn posting<'a>(&'a self, value: &'a V, at: usize) -> Posting<'a, V, O> {
        let Bucket { place, owners } = &self.buckets[at];
        Posting {
            value,
            place: *place,
            owners,
        }
    }
    /// All values in the order of their places, which sorts them.
    pub fn iter(&self) -> impl ExactSizeIterator<Item = Posting<'_, V, O>> {
        let values = self.values.iter();
        let mut all: Vec<_> = values.map(|(value, at)| self.posting(value, *at)).collect();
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
