//! Segments that keep objects in fewer bytes and give back exactly what was put in.
//!
//! **An object keeps its identity,** which is the digest of its bytes as `docs/ordered2-format.md`
//! describes them. Only what lies on disk is another form of them: several chunks share a
//! block of columns. Reading makes the bytes again and compares the digest, so nothing in
//! a block has to be believed, and nothing above storage can tell the difference.
//!
//! The form of a block follows from no rule that a reader has to repeat. A later writer can
//! choose better columns without changing an identity.
//!
//! **This is an experiment,** and only the calls of the feature `dense` begin to write it.
//!
//! | Bytes | Content |
//! |---|---|
//! | 8 | `KTSEG004` |
//! | | Blocks, one after the other |
//! | 32 per object | Digests, in the order of the blocks |
//! | 4 per object | Numbers of the objects, in the order of their digests |
//! | 16 per block | Number of its first object, and where it begins |
//! | 40 | Numbers of objects and blocks, where the digests begin, the whole length, `KTSEG004` |
//!
//! The pin of a segment is the digest of everything behind the blocks.
//!
//! **What one damaged byte can take.** In the directory: nothing silently, since its digest is
//! the pin of the segment. In a block: at most the objects of that block. A block ends with
//! the chunk that brings it to 128 entries or 64 KiB, and never has more than 256 entries, or
//! 128 objects that are no chunks. Objects whose digest still fits are read all the same. No
//! block depends on the bytes of another one. An inner chunk takes the digests of its children
//! from the directory.
mod block;
#[cfg(feature = "dense")]
pub(crate) mod changed;
mod column;
#[cfg(feature = "dense")]
mod delta;
#[cfg(all(test, feature = "dense"))]
mod forged;
#[cfg(feature = "dense")]
pub mod lab;
#[cfg(feature = "dense")]
pub(crate) mod list;
mod names;
mod reader;
mod record;
mod table;
#[cfg(test)]
mod tests;
mod writer;

#[cfg(feature = "dense")]
pub(crate) use block::node_keys;
#[cfg(feature = "dense")]
pub(crate) use changed::DEEPEST;
#[cfg(feature = "dense")]
pub(crate) use column::Lookup;
pub(crate) use reader::Dense;
#[cfg(feature = "dense")]
pub(crate) use reader::{measure, Bytes, TAIL};
#[cfg(feature = "dense")]
pub(crate) use writer::{level, map_of};
pub(crate) use writer::{table_of, DenseWriter};

use super::wire::{PIN, WORD};

pub(crate) const MAGIC: &[u8; 8] = b"KTSEG004";
/// Whether a pack begins as a dense one, of either form. Only repositories with the
/// feature `dense` have such packs.
#[cfg_attr(not(feature = "dense"), allow(dead_code))]
pub(crate) fn is_dense(bytes: &[u8]) -> bool {
    bytes.starts_with(MAGIC) || bytes.starts_with(PLACED_MAGIC)
}
/// The same with a table of places in the directory.
pub(crate) const PLACED_MAGIC: &[u8; 8] = b"KTSEG007";
/// Bytes behind the directory proper. The pin covers them.
pub(crate) const FOOT: usize = 4 * WORD + MAGIC.len();
/// The same in a pack with a table of places, which also says how many and where.
pub(crate) const PLACED_FOOT: usize = 6 * WORD + PLACED_MAGIC.len();
const NUMBER: usize = 4;
const PLACE: usize = 2 * WORD;
/// What a directory has for each object.
const ENTRY: usize = PIN + NUMBER;
/// A block ends when its chunks have so many bytes, however few entries that is. Reading
/// one object makes its whole block again.
const LONG: usize = 64 << 10;
