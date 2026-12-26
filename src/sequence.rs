//! Members in a line that can be cut into groups, with the place of each one.
//!
//! The number of a node says when it was allocated, and nodes of other kinds
//! can come between. A position here counts members only, in the order in which
//! they were appended.
//!
//! ```
//! use knotrail::sequence::{Place, Sequence};
//!
//! // Containers are loaded in this order. A train leaves after the second.
//! let mut loaded = Sequence::new();
//! loaded.push(70)?;
//! loaded.push(12)?;
//! loaded.cut();
//! loaded.push(45)?;
//!
//! assert_eq!(loaded.as_slice(), [70, 12, 45]);
//! assert_eq!(loaded.position(&12), Some(1));
//! // Neighbours are found across a cut.
//! assert_eq!((loaded.before(&12), loaded.after(&12)), (Some(70), Some(45)));
//! assert_eq!(loaded.place(&45), Some(Place { group: 1, offset: 0 }));
//! assert_eq!((loaded.cuts(), loaded.open()), (1, &[45][..]));
//! # Ok::<(), knotrail::sequence::Repeated>(())
//! ```
use std::{
    collections::{hash_map::Entry, HashMap},
    error, fmt,
    hash::Hash,
};

/// A member that is already in the sequence was refused. Nothing changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Repeated;
impl fmt::Display for Repeated {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("the member is already in the sequence")
    }
}
impl error::Error for Repeated {}

/// Where a member is among the groups.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Place {
    /// How many cuts come before it.
    pub group: usize,
    /// How many members of its group come before it.
    pub offset: usize,
}

/// Members in the order in which they were appended, each at most once.
///
/// It changes only at its end. [`pop`](Self::pop) undoes a push and
/// [`undo_cut`](Self::undo_cut) a cut, exactly, if the latest edit is undone
/// first. Each refuses to undo the other's edit.
///
/// Every member takes an entry in a list and one in a hash table.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sequence<M: Eq + Hash> {
    members: Vec<M>,
    positions: HashMap<M, usize>,
    /// How many members there were at each cut, so it never descends.
    cuts: Vec<usize>,
}
impl<M: Eq + Hash> Default for Sequence<M> {
    fn default() -> Self {
        Self {
            members: Vec::new(),
            positions: HashMap::new(),
            cuts: Vec::new(),
        }
    }
}
impl<M: Copy + Eq + Hash> Sequence<M> {
    /// No members and no cuts yet.
    pub fn new() -> Self {
        Self::default()
    }
    /// Append a member to the open group and return its position. Takes
    /// amortised constant time.
    pub fn push(&mut self, member: M) -> Result<usize, Repeated> {
        let Entry::Vacant(entry) = self.positions.entry(member) else {
            return Err(Repeated);
        };
        let position = self.members.len();
        entry.insert(position);
        self.members.push(member);
        Ok(position)
    }
    /// Take the last member back, or None if the open group has none. Members
    /// before the latest cut stay until that is undone. Takes constant time.
    pub fn pop(&mut self) -> Option<M> {
        if self.open().is_empty() {
            return None;
        }
        let member = self.members.pop()?;
        self.positions.remove(&member);
        Some(member)
    }
    /// End the open group, which can be empty, and begin the next. Takes
    /// amortised constant time.
    pub fn cut(&mut self) {
        self.cuts.push(self.members.len());
    }
    /// Take the latest cut back. Returns false and changes nothing if there is
    /// none or a member came after it. Takes constant time.
    pub fn undo_cut(&mut self) -> bool {
        let is_latest = self.cuts.last() == Some(&self.members.len());
        if is_latest {
            self.cuts.pop();
        }
        is_latest
    }
    /// All members in order, whatever the cuts.
    pub fn as_slice(&self) -> &[M] {
        &self.members
    }
    /// How many members there are.
    pub fn len(&self) -> usize {
        self.members.len()
    }
    /// Whether there are no members. There can still be cuts.
    pub fn is_empty(&self) -> bool {
        self.members.is_empty()
    }
    /// The last member, also if a cut came after it.
    pub fn last(&self) -> Option<M> {
        self.members.last().copied()
    }
    /// How many members come before this one. Takes one lookup.
    pub fn position(&self, member: &M) -> Option<usize> {
        self.positions.get(member).copied()
    }
    /// The member right before this one, also across a cut. Takes one lookup.
    pub fn before(&self, member: &M) -> Option<M> {
        let position = self.position(member)?.checked_sub(1)?;
        Some(self.members[position])
    }
    /// The member right after this one, also across a cut. Takes one lookup.
    pub fn after(&self, member: &M) -> Option<M> {
        self.members.get(self.position(member)? + 1).copied()
    }
    /// How many cuts there are, which is also the number of the open group.
    /// Takes constant time.
    pub fn cuts(&self) -> usize {
        self.cuts.len()
    }
    /// The members since the latest cut. Their number is the offset that the
    /// next one gets. Takes constant time.
    pub fn open(&self) -> &[M] {
        &self.members[self.cuts.last().copied().unwrap_or(0)..]
    }
    /// The members of a group, the open one included, or None if there is no
    /// such group. Takes constant time.
    pub fn group(&self, group: usize) -> Option<&[M]> {
        if group == self.cuts.len() {
            return Some(self.open());
        }
        let end = *self.cuts.get(group)?;
        Some(&self.members[self.start(group)..end])
    }
    /// The group of a member and its offset there. Takes one lookup and a
    /// binary search among the cuts.
    pub fn place(&self, member: &M) -> Option<Place> {
        let position = self.position(member)?;
        let group = self.cuts.partition_point(|cut| *cut <= position);
        let offset = position - self.start(group);
        Some(Place { group, offset })
    }
    fn start(&self, group: usize) -> usize {
        group.checked_sub(1).map_or(0, |cut| self.cuts[cut])
    }
}
