//! Canonical ordered maps cut into content-addressed chunks.
//!
//! The chunk boundaries depend only on the entries, never on the order in
//! which edits arrived. Equal maps therefore have equal roots, and an edit
//! rewrites the touched chunks plus one path to the root.
//!
//! Nothing here knows about graphs. A [`Shape`] identifies a map.
mod build;
pub(crate) mod chunk;
mod diff;
mod opened;
mod read;
mod update;

pub(crate) use build::MapBuilder;
pub(crate) use diff::{diff, Delta};
pub(crate) use opened::Opened;
#[cfg(feature = "dense")]
pub(crate) use read::replaced;
#[cfg(feature = "compute")]
pub(crate) use read::Entries;
pub(crate) use read::{count, get, reach, scan};
pub(crate) use update::{update, Changes};

/// Most words a key of a graph's map can have. Maps of anything else say how
/// many they need.
pub(crate) const WORDS: usize = 3;
/// Composite key. Words beyond the map's width are zero and are not stored.
pub(crate) type Key<const W: usize = WORDS> = [u64; W];

/// Distinguishes one kind of map from another in the hashed bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Shape<const W: usize = WORDS> {
    pub tag: u8,
    /// Stored words per key.
    pub width: usize,
}
