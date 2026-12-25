//! Resident directory of one pinned map for repeated lookups.
use super::{chunk::Chunk, Key, Shape};
use crate::{
    ordered2::store::Objects,
    snapshot::{Error, Pin},
};
use std::sync::OnceLock;

/// Skips the upper levels of a map and remembers every leaf it opens.
///
/// Opening reads about one entry per thousand. Remembered leaves are borrowed
/// views, not copies. Everything here can be rebuilt from the root.
pub(crate) struct Fence<'a> {
    shape: Shape,
    /// Last key below each parent, in order.
    last: Vec<Key>,
    parents: Vec<Parent<'a>>,
}
/// A chunk at level one, or the root alone if it is a leaf.
struct Parent<'a> {
    chunk: Chunk<'a>,
    leaves: OnceLock<Box<[OnceLock<Chunk<'a>>]>>,
}
impl<'a> Parent<'a> {
    fn leaf(&self, store: &'a impl Objects, shape: Shape, i: usize) -> Result<Chunk<'a>, Error> {
        let leaves = self
            .leaves
            .get_or_init(|| (0..self.chunk.len).map(|_| OnceLock::new()).collect());
        if let Some(leaf) = leaves[i].get() {
            return Ok(*leaf);
        }
        let leaf = Chunk::child(store, &self.chunk.link(i)?, shape, 0)?;
        Ok(*leaves[i].get_or_init(|| leaf))
    }
}
impl<'a> Fence<'a> {
    pub fn open(store: &'a impl Objects, shape: Shape, root: &Pin) -> Result<Self, Error> {
        let mut chunks = vec![Chunk::open(store.get(root)?, shape)?];
        while chunks[0].level > 1 {
            let mut below = vec![];
            for c in &chunks {
                for i in 0..c.len {
                    below.push(Chunk::child(store, &c.link(i)?, shape, c.level - 1)?);
                }
            }
            chunks = below;
        }
        // Only an empty map has an empty chunk, and then nothing is found.
        chunks.retain(|c| c.len > 0);
        let last = chunks.iter().map(|c| c.key(c.len - 1));
        let parent = |chunk: &Chunk<'a>| Parent {
            chunk: *chunk,
            leaves: OnceLock::new(),
        };
        Ok(Self {
            shape,
            last: last.collect::<Result<_, _>>()?,
            parents: chunks.iter().map(parent).collect(),
        })
    }
    pub fn contains(&self, store: &'a impl Objects, key: &Key) -> Result<bool, Error> {
        let mut found = false;
        self.scan(store, key, |next, _| {
            found = next == *key;
            Ok(false)
        })?;
        Ok(found)
    }
    /// Visit entries from a key in order until the callback returns false.
    pub fn scan(
        &self,
        store: &'a impl Objects,
        from: &Key,
        mut each: impl FnMut(Key, &'a [u8]) -> Result<bool, Error>,
    ) -> Result<(), Error> {
        // Only the first chunk on each level can start before the key.
        let mut from = Some(from);
        let first = self.last.partition_point(|last| Some(last) < from);
        for parent in &self.parents[first..] {
            let is_root = parent.chunk.level == 0;
            let children = match (is_root, from) {
                (true, _) => 0..1,
                (_, Some(key)) => parent.chunk.lower(key)?..parent.chunk.len,
                _ => 0..parent.chunk.len,
            };
            for i in children {
                let leaf = match is_root {
                    true => parent.chunk,
                    false => parent.leaf(store, self.shape, i)?,
                };
                let start = from.take().map_or(Ok(0), |key| leaf.lower(key))?;
                for i in start..leaf.len {
                    if !each(leaf.key(i)?, leaf.value(i)?)? {
                        return Ok(());
                    }
                }
            }
        }
        Ok(())
    }
}
