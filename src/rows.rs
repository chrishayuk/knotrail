//! One row of values per owner, all of the same width and in one array.
//!
//! ```
//! use knotrail::rows::Rows;
//!
//! let mut rows = Rows::new(2);
//! rows.set("a", &[1.0, 2.0])?;
//! rows.set("b", &[3.0, 4.0])?;
//! rows.set("a", &[5.0, 6.0])?;
//! // Rows stay where they were first written.
//! assert_eq!(rows.owners(), ["a", "b"]);
//! assert_eq!(rows.of(&"a"), Some(&[5.0, 6.0][..]));
//! assert_eq!(rows.of(&"c"), None);
//! # Ok::<(), knotrail::rows::WrongWidth>(())
//! ```
use std::{
    collections::{HashMap, HashSet},
    error, fmt,
    hash::Hash,
};

/// A row of the wrong length was refused. Nothing changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WrongWidth;
impl fmt::Display for WrongWidth {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a row of the wrong length")
    }
}
impl error::Error for WrongWidth {}

/// Rows in the order in which their owners first got one.
#[derive(Clone, Debug, PartialEq)]
pub struct Rows<O: Eq + Hash, V> {
    width: usize,
    values: Vec<V>,
    owners: Vec<O>,
    positions: HashMap<O, usize>,
}
impl<O: Copy + Eq + Hash, V: Copy> Rows<O, V> {
    /// No rows yet, with this many values in each. Panics if that is zero.
    pub fn new(width: usize) -> Self {
        assert!(width > 0, "rows need at least one value");
        Self {
            width,
            values: Vec::new(),
            owners: Vec::new(),
            positions: HashMap::new(),
        }
    }
    /// Values per row.
    pub fn width(&self) -> usize {
        self.width
    }
    /// How many rows there are.
    pub fn len(&self) -> usize {
        self.owners.len()
    }
    /// Whether there are no rows.
    pub fn is_empty(&self) -> bool {
        self.owners.is_empty()
    }
    /// The owner of each row, by position.
    pub fn owners(&self) -> &[O] {
        &self.owners
    }
    /// The values of all rows, one row after the other.
    pub fn values(&self) -> &[V] {
        &self.values
    }
    /// The row at a position. Panics if there is none.
    pub fn row(&self, position: usize) -> &[V] {
        &self.values[position * self.width..(position + 1) * self.width]
    }
    /// Where the row of an owner is. An owner without a row is not the same as
    /// one whose row is all zeros.
    pub fn position(&self, owner: &O) -> Option<usize> {
        self.positions.get(owner).copied()
    }
    /// The row of an owner.
    pub fn of(&self, owner: &O) -> Option<&[V]> {
        Some(self.row(self.position(owner)?))
    }
    /// Owners with their rows, by position.
    pub fn iter(&self) -> impl ExactSizeIterator<Item = (O, &[V])> {
        let rows = self.values.chunks_exact(self.width);
        self.owners.iter().copied().zip(rows)
    }
    /// Give an owner a row, or replace the values in the one it has. Returns
    /// whether the row is new. To undo it, [`pop`](Self::pop) a new row or set
    /// the old values again.
    pub fn set(&mut self, owner: O, values: &[V]) -> Result<bool, WrongWidth> {
        if values.len() != self.width {
            return Err(WrongWidth);
        }
        if let Some(at) = self.position(&owner) {
            let start = at * self.width;
            self.values[start..start + self.width].copy_from_slice(values);
            return Ok(false);
        }
        self.positions.insert(owner, self.len());
        self.owners.push(owner);
        self.values.extend_from_slice(values);
        Ok(true)
    }
    /// Remove the last row and return its owner.
    pub fn pop(&mut self) -> Option<O> {
        let owner = self.owners.pop()?;
        self.positions.remove(&owner);
        self.values.truncate(self.owners.len() * self.width);
        Some(owner)
    }
    /// Give the owners of the rows from a position on new names, or remove
    /// their rows with None. The others move together and keep their order.
    /// Rows before that position are not looked at. This suits owners renumbered
    /// by [`compact`](crate::compact), whose rows are the last ones.
    ///
    /// Panics if two rows would end up with the same owner. Nothing changes
    /// then, nor if `name` panics.
    pub fn rename_from(&mut self, position: usize, name: impl FnMut(O) -> Option<O>) {
        let start = position.min(self.len());
        let names: Vec<_> = self.owners[start..].iter().copied().map(name).collect();
        let mut seen = HashSet::new();
        for owner in names.iter().flatten() {
            let is_before = self.position(owner).is_some_and(|at| at < start);
            assert!(!is_before && seen.insert(owner), "two rows with one owner");
        }
        for owner in &self.owners[start..] {
            self.positions.remove(owner);
        }
        let mut kept = start;
        for (at, owner) in (start..).zip(names) {
            let Some(owner) = owner else {
                continue;
            };
            self.positions.insert(owner, kept);
            self.owners[kept] = owner;
            let row = at * self.width..(at + 1) * self.width;
            self.values.copy_within(row, kept * self.width);
            kept += 1;
        }
        self.owners.truncate(kept);
        self.values.truncate(kept * self.width);
    }
}
