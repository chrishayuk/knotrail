//! Mutable incident rows for applications with destination-local insertion order.
//! A row belongs to one destination in one graph. Persist the ordered pairs to
//! reconstruct it. A source can include a stable use ID for occurrence edits.
use std::collections::BTreeMap;

/// One authoritative arrival sequence with derived per-type positions.
/// Appends index one position. Interior changes rebuild positions in O(n log k)
/// for n entries and k kinds. Read iterators borrow the row without allocating.
#[derive(Clone, Debug)]
pub struct Incoming<R, S> {
    order: Vec<(R, S)>,
    index: BTreeMap<R, Vec<usize>>,
}
impl<R, S> Default for Incoming<R, S> {
    fn default() -> Self {
        Self::EMPTY
    }
}
impl<R, S> Incoming<R, S> {
    /// A row without uses.
    pub const EMPTY: Self = Self {
        order: Vec::new(),
        index: BTreeMap::new(),
    };
    /// Whether the row has no occurrences.
    pub fn is_empty(&self) -> bool {
        self.order.is_empty()
    }
    /// Ordered pairs for reconstruction, including parallel arrivals.
    pub fn entries(&self) -> &[(R, S)] {
        &self.order
    }
}
impl<R: Copy + Ord, S: Copy + Eq> Incoming<R, S> {
    /// Append at this destination, even if an equal pair already exists.
    pub fn push(&mut self, pair: (R, S)) {
        self.index.entry(pair.0).or_default().push(self.order.len());
        self.order.push(pair);
    }
    fn rebuild(&mut self) {
        self.index.clear();
        for (i, (kind, _)) in self.order.iter().enumerate() {
            self.index.entry(*kind).or_default().push(i);
        }
    }
    /// Retype the first match in place or delete it.
    pub fn change(&mut self, old: R, source: S, new: Option<R>) -> bool {
        self.revise(old, source, new).is_some()
    }
    /// Like change, returning the prior position across all kinds.
    pub fn revise(&mut self, old: R, source: S, new: Option<R>) -> Option<usize> {
        let i = *self
            .index
            .get(&old)?
            .iter()
            .find(|&&i| self.order[i].1 == source)?;
        if let Some(kind) = new {
            self.order[i].0 = kind;
        } else {
            self.order.remove(i);
        }
        self.rebuild();
        Some(i)
    }
    /// Undo a removal in reverse journal order. Panics on an out-of-range rank.
    pub fn restore(&mut self, kind: R, source: S, rank: usize) {
        self.order.insert(rank, (kind, source));
        self.rebuild();
    }
    /// Undo the last append. Panics before mutation for a mismatched tail.
    pub fn undo_append(&mut self, kind: R, source: S) {
        assert!(self.order.last() == Some(&(kind, source)));
        self.order.pop();
        let positions = self.index.get_mut(&kind).unwrap();
        positions.pop();
        if positions.is_empty() {
            self.index.remove(&kind);
        }
    }
    /// Indexed, hits only, preserving duplicate arrivals.
    pub fn sources(&self, kind: R) -> impl ExactSizeIterator<Item = S> + '_ {
        self.index
            .get(&kind)
            .map_or(&[][..], Vec::as_slice)
            .iter()
            .map(|&i| self.order[i].1)
    }
    /// One result per inspected position. Duplicate filters match only once.
    pub fn typed_visits<const N: usize>(
        &self,
        kinds: [Option<R>; N],
    ) -> impl ExactSizeIterator<Item = Option<(R, S)>> + '_ {
        self.order
            .iter()
            .map(move |&pair| kinds.contains(&Some(pair.0)).then_some(pair))
    }
    /// Like typed_visits, projecting sources and retaining misses for accounting.
    pub fn visits<const N: usize>(
        &self,
        kinds: [Option<R>; N],
    ) -> impl ExactSizeIterator<Item = Option<S>> + '_ {
        self.typed_visits(kinds).map(|p| p.map(|(_, s)| s))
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
    assert_eq!(row.entries(), initial.entries());
    assert_eq!(row.revise(2, 4, Some(1)), Some(1));
    assert!(row.sources(1).eq([3, 4, 3]));
    let mut iter = row.visits([Some(1), None, Some(1)]);
    assert_eq!(iter.next(), Some(Some(3)));
    assert_eq!(iter.len(), 3);
    assert!(iter.eq([Some(4), Some(3), None]));
    assert!(row.typed_visits([]).eq([None; 4]));
}
