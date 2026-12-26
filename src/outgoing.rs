//! Ordered outgoing uses, indexed by relationship for selective reads.
//!
//! The slot of a use is its position among all uses of its owner. The index
//! holds slots only, so an application keeps one copy of each use.

/// A use that knows its own relationship.
pub trait Related {
    /// Groups uses for selective reads. Its order is never visible.
    type Kind: Copy + Ord;
    /// The relationship. It must depend only on the use.
    fn kind(&self) -> Self::Kind;
}
/// The uses of one owner in slot order. Equal uses stay separate.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Outgoing<E: Related> {
    uses: Vec<E>,
    /// Sorted, with one entry for each use.
    index: Vec<(E::Kind, usize)>,
}
impl<E: Related> Default for Outgoing<E> {
    fn default() -> Self {
        Self::EMPTY
    }
}
impl<E: Related> Outgoing<E> {
    /// Empty row with no allocations.
    pub const EMPTY: Self = Self {
        uses: Vec::new(),
        index: Vec::new(),
    };
    /// Every use in slot order.
    pub fn as_slice(&self) -> &[E] {
        &self.uses
    }
    /// Append a use. This moves index entries of greater relationships.
    pub fn push(&mut self, new: E) {
        let kind = new.kind();
        // The new slot is the greatest, so comparing relationships is enough.
        let at = self.index.partition_point(|e| e.0 <= kind);
        self.index.insert(at, (kind, self.uses.len()));
        self.uses.push(new);
    }
    /// Take the last use back. This undoes a push exactly.
    pub fn pop(&mut self) -> Option<E> {
        let last = self.uses.pop()?;
        self.unindex((last.kind(), self.uses.len()));
        Some(last)
    }
    /// Replace the use in one slot and return the old one, or give the new one
    /// back if there is no such slot. Replacing again undoes it exactly.
    pub fn replace(&mut self, slot: usize, new: E) -> Result<E, E> {
        let Some(place) = self.uses.get_mut(slot) else {
            return Err(new);
        };
        let (before, after) = (place.kind(), new.kind());
        let old = std::mem::replace(place, new);
        if before != after {
            self.unindex((before, slot));
            let at = self.index.partition_point(|e| *e < (after, slot));
            self.index.insert(at, (after, slot));
        }
        Ok(old)
    }
    /// Change every use in place, in slot order. The index is only rebuilt if
    /// a relationship changed.
    ///
    /// If the callback panics, the changes up to there stay.
    pub fn update(&mut self, mut change: impl FnMut(&mut E)) {
        let mut mending = Mending::new(self);
        let Mending { row, is_stale } = &mut mending;
        for each in &mut row.uses {
            let was_stale = std::mem::replace(is_stale, true);
            let before = each.kind();
            change(each);
            *is_stale = was_stale || before != each.kind();
        }
    }
    /// Remove every use of one relationship, in slot order. Each is handed
    /// over with the number of remaining uses before it, which is what
    /// [`Outgoing::restore`] needs.
    ///
    /// If the callback panics, those not handed over yet stay.
    pub fn remove(&mut self, kind: E::Kind, mut removed: impl FnMut(usize, E)) {
        let range = self.range(kind);
        if range.is_empty() {
            return;
        }
        let mut mending = Mending::new(self);
        let Mending { row, is_stale } = &mut mending;
        *is_stale = true;
        let Outgoing { uses, index } = &mut **row;
        // Later slots move down by the number of removed ones before them.
        let (before, rest) = index.split_at_mut(range.start);
        let (gone, after) = rest.split_at_mut(range.len());
        for (_, slot) in before.iter_mut().chain(after) {
            *slot -= gone.partition_point(|(_, removed)| removed < slot);
        }
        let slots = gone.iter().map(|e| e.1);
        let uses = uses.extract_if(.., |each| each.kind() == kind);
        for (earlier, (slot, each)) in slots.zip(uses).enumerate() {
            removed(slot - earlier, each);
        }
        index.drain(range);
        *is_stale = false;
    }
    fn unindex(&mut self, entry: (E::Kind, usize)) {
        let at = self.index.partition_point(|e| *e < entry);
        self.index.remove(at);
    }
    fn reindex(&mut self) {
        let kinds = self.uses.iter().map(E::kind);
        self.index.clear();
        self.index.extend(kinds.zip(0..));
        self.index.sort_unstable();
    }
    fn range(&self, kind: E::Kind) -> std::ops::Range<usize> {
        let start = self.index.partition_point(|e| e.0 < kind);
        start..self.index.partition_point(|e| e.0 <= kind)
    }
    /// Slots of one relationship in ascending order. Other uses are not read.
    pub fn slots(
        &self,
        kind: E::Kind,
    ) -> impl DoubleEndedIterator<Item = usize> + ExactSizeIterator + '_ {
        self.index[self.range(kind)].iter().map(|e| e.1)
    }
    /// Uses of one relationship in slot order. Other uses are not read.
    pub fn of(
        &self,
        kind: E::Kind,
    ) -> impl DoubleEndedIterator<Item = &E> + ExactSizeIterator + '_ {
        self.slots(kind).map(|slot| &self.uses[slot])
    }
    /// One entry for each slot from the given one on, with None where the use
    /// has another relationship, so a caller can charge for every slot.
    ///
    /// A use is looked at only when its entry is taken, from either end. Pass
    /// the first slot here, since skipping entries still looks at them. A
    /// repeated or absent filter changes nothing. A slot past the end gives
    /// no entries.
    pub fn visits<const N: usize>(
        &self,
        kinds: [Option<E::Kind>; N],
        from: usize,
    ) -> impl DoubleEndedIterator<Item = Option<&E>> + ExactSizeIterator + '_ {
        let rest = self.uses.get(from..).unwrap_or_default();
        rest.iter()
            .map(move |each| kinds.contains(&Some(each.kind())).then_some(each))
    }
}
impl<E: Related + Copy> Outgoing<E> {
    /// Put removed uses back, as reported by [`Outgoing::remove`] and in the
    /// same order. Each remaining use moves at most once.
    ///
    /// Panics before it changes anything if a position is out of order or past
    /// the end. If the iterator itself panics later, the row can hold any of
    /// these uses in the wrong place, but the index agrees with it.
    pub fn restore(
        &mut self,
        removed: impl DoubleEndedIterator<Item = (usize, E)> + ExactSizeIterator + Clone,
    ) {
        let mut end = self.uses.len();
        let positions = removed.clone().map(|(before, _)| before);
        assert!(positions.is_sorted() && removed.clone().all(|(before, _)| before <= end));
        let Some((_, filler)) = removed.clone().next() else {
            return;
        };
        let mending = Mending {
            row: self,
            is_stale: true,
        };
        let uses = &mut mending.row.uses;
        uses.resize(end + removed.len(), filler);
        for (earlier, (before, each)) in removed.enumerate().rev() {
            let slot = before + earlier;
            uses.copy_within(before..end, slot + 1);
            uses[slot] = each;
            end = before;
        }
    }
}
/// A row whose index is made anew in the end if it has to be, also after a
/// panic in a callback.
struct Mending<'a, E: Related> {
    row: &'a mut Outgoing<E>,
    is_stale: bool,
}
impl<'a, E: Related> Mending<'a, E> {
    fn new(row: &'a mut Outgoing<E>) -> Self {
        let is_stale = false;
        Self { row, is_stale }
    }
}
impl<E: Related> Drop for Mending<'_, E> {
    fn drop(&mut self) {
        if self.is_stale {
            self.row.reindex();
        }
    }
}
