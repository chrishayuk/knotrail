//! Ordered incoming uses, grouped by relationship for selective reads.
//! The caller persists destination-local insertion order independently of outgoing slots.
type Bucket<R, S> = (R, Vec<(usize, S)>);

/// Each use stores its position across all groups and its source. Appending an
/// existing type takes logarithmic lookup and amortised constant insertion.
/// Removing and restoring interior entries shift ranks in linear time.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Incoming<R, S> {
    buckets: Vec<Bucket<R, S>>,
    count: usize,
}
impl<R, S> Default for Incoming<R, S> {
    fn default() -> Self {
        Self::EMPTY
    }
}
impl<R, S> Incoming<R, S> {
    /// Empty row with no allocations.
    pub const EMPTY: Self = Self {
        buckets: Vec::new(),
        count: 0,
    };
    /// Whether there are any incoming uses.
    pub fn is_empty(&self) -> bool {
        self.count == 0
    }
}
impl<R: Copy + Ord, S: Copy + Eq> Incoming<R, S> {
    fn locate(&self, key: R) -> Result<usize, usize> {
        self.buckets.binary_search_by(|b| b.0.cmp(&key))
    }
    fn slice(&self, key: R) -> &[(usize, S)] {
        match self.locate(key) {
            Ok(i) => &self.buckets[i].1,
            Err(_) => &[],
        }
    }
    fn insert_at(&mut self, key: R, rank: usize, source: S) {
        let i = match self.locate(key) {
            Ok(i) => i,
            Err(i) => {
                self.buckets.insert(i, (key, Vec::new()));
                i
            }
        };
        let items = &mut self.buckets[i].1;
        let offset = if rank == self.count {
            items.len()
        } else {
            items.partition_point(|e| e.0 < rank)
        };
        items.insert(offset, (rank, source));
    }
    /// Append a use, including equal pairs.
    pub fn push(&mut self, pair: (R, S)) {
        self.insert_at(pair.0, self.count, pair.1);
        self.count += 1;
    }
    /// Retype the first matching use at its existing rank or remove it.
    pub fn change(&mut self, old: R, source: S, new: Option<R>) -> bool {
        self.revise(old, source, new).is_some()
    }
    /// Like change, returning the prior position across all kinds.
    pub fn revise(&mut self, old: R, source: S, new: Option<R>) -> Option<usize> {
        let i = self.locate(old).ok()?;
        let entries = &mut self.buckets[i].1;
        let offset = entries.iter().position(|e| e.1 == source)?;
        if Some(old) == new {
            return Some(entries[offset].0);
        }
        let rank = entries.remove(offset).0;
        if entries.is_empty() {
            self.buckets.remove(i);
        }
        match new {
            Some(key) => self.insert_at(key, rank, source),
            None => {
                self.shift(rank, false);
                self.count -= 1;
            }
        }
        Some(rank)
    }
    /// Take the use of one kind at a rank, or None if there is none. This undoes
    /// [`Incoming::restore`] exactly.
    pub fn take(&mut self, key: R, rank: usize) -> Option<S> {
        let i = self.locate(key).ok()?;
        let entries = &mut self.buckets[i].1;
        let offset = entries.binary_search_by_key(&rank, |e| e.0).ok()?;
        let source = entries.remove(offset).1;
        if entries.is_empty() {
            self.buckets.remove(i);
        }
        self.shift(rank, false);
        self.count -= 1;
        Some(source)
    }
    /// Remove every use that this says is gone, and keep the order of the
    /// others. Each is looked at once, however many go. The order of the calls
    /// is not specified. Without any left, no memory is held.
    pub fn remove_where(&mut self, mut is_gone: impl FnMut(R, S) -> bool) {
        let mut gone = vec![];
        for (kind, entries) in &mut self.buckets {
            entries.retain(|(rank, source)| {
                let goes = is_gone(*kind, *source);
                goes.then(|| gone.push(*rank));
                !goes
            });
        }
        if gone.is_empty() {
            return;
        }
        self.count -= gone.len();
        gone.sort_unstable();
        self.buckets.retain(|(_, entries)| !entries.is_empty());
        for (rank, _) in self.buckets.iter_mut().flat_map(|bucket| &mut bucket.1) {
            *rank -= gone.partition_point(|removed| removed < rank);
        }
        if self.is_empty() {
            *self = Self::EMPTY;
        }
    }
    /// Whether this holds for any use. The order of the calls is not specified.
    pub fn any(&self, mut is_meant: impl FnMut(R, S) -> bool) -> bool {
        let mut all = self.buckets.iter();
        all.any(|(kind, entries)| entries.iter().any(|(_, source)| is_meant(*kind, *source)))
    }
    fn shift(&mut self, start: usize, forward: bool) {
        for (_, items) in &mut self.buckets {
            let i = items.partition_point(|entry| entry.0 < start);
            for (rank, _) in &mut items[i..] {
                if forward {
                    *rank += 1
                } else {
                    *rank -= 1
                }
            }
        }
    }
    /// Restore a deletion in reverse journal order. Panics for invalid ranks.
    pub fn restore(&mut self, key: R, source: S, rank: usize) {
        assert!(rank <= self.count);
        self.shift(rank, true);
        self.insert_at(key, rank, source);
        self.count += 1;
    }
    /// Undo the tail append. Panics before mutation on a mismatched tail.
    pub fn undo_append(&mut self, key: R, source: S) {
        let i = self.locate(key).expect("unknown tail kind");
        let entries = &mut self.buckets[i].1;
        assert!(entries.last() == Some(&(self.count - 1, source)));
        entries.pop();
        if entries.is_empty() {
            self.buckets.remove(i);
        }
        self.count -= 1;
    }
    /// Restricted to one kind. Each entry contributes once.
    pub fn sources(&self, key: R) -> impl ExactSizeIterator<Item = S> + '_ {
        self.slice(key).iter().map(|v| v.1)
    }
    /// One result per inspected position. Repeated filters never multiply hits.
    /// Uses N borrowed cursors, then O(N) comparisons per requested position.
    pub fn typed_visits<const N: usize>(
        &self,
        kinds: [Option<R>; N],
    ) -> impl ExactSizeIterator<Item = Option<(R, S)>> + '_ {
        let mut cursors = kinds.map(|k| k.map_or(&[][..], |r| self.slice(r)));
        (0..self.count).map(move |rank| {
            let mut result = None;
            for (key, cursor) in kinds.iter().zip(&mut cursors) {
                if let Some((&(position, source), tail)) = cursor.split_first() {
                    if position == rank {
                        *cursor = tail;
                        result = key.map(|kind| (kind, source));
                    }
                }
            }
            result
        })
    }
    /// Project sources, retaining misses for visit accounting.
    pub fn visits<const N: usize>(
        &self,
        kinds: [Option<R>; N],
    ) -> impl ExactSizeIterator<Item = Option<S>> + '_ {
        self.typed_visits(kinds).map(|pair| pair.map(|p| p.1))
    }
}
#[test]
fn interleaved_undo() {
    let mut row = Incoming::EMPTY;
    for pair in [(1, 3), (2, 4), (1, 3), (3, 5)] {
        row.push(pair);
    }
    let initial = row.clone();
    let rank = row.revise(1, 3, None).unwrap();
    row.push((1, 3));
    row.undo_append(1, 3);
    row.restore(1, 3, rank);
    assert_eq!(row, initial);
    assert_eq!(row.revise(2, 4, Some(1)), Some(1));
    assert!(row.sources(1).eq([3, 4, 3]));
    let mut iter = row.visits([Some(1), None, Some(1)]);
    assert_eq!(iter.next(), Some(Some(3)));
    assert_eq!(iter.len(), 3);
    assert!(iter.eq([Some(4), Some(3), None]));
    assert!(row.typed_visits([]).eq([None; 4]));
}
