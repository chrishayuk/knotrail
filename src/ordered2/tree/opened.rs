//! Remembers the chunks of one pinned map that lookups opened.
use super::{chunk::Chunk, Key, Shape, WORDS};
use crate::{ordered2::store::Objects, Error, Pin};
use std::sync::OnceLock;

/// One pinned map for repeated lookups. Every chunk is opened and checked
/// once, when a lookup first needs it. Chunks are borrowed views, not copies.
/// Everything here can be rebuilt from the root.
pub(crate) struct Opened<'a, S, const W: usize = WORDS> {
    store: &'a S,
    shape: Shape<W>,
    pin: Pin,
    root: OnceLock<Branch<'a, W>>,
}
/// A chunk with those of its children that were needed so far.
struct Branch<'a, const W: usize> {
    chunk: Chunk<'a, W>,
    below: OnceLock<Below<'a, W>>,
}
struct Below<'a, const W: usize> {
    /// Last key of each child, unpacked because every lookup searches them.
    last: Box<[Key<W>]>,
    children: Box<[Child<'a, W>]>,
}
/// Boxed, so that a parent with one opened child stays small.
type Child<'a, const W: usize> = OnceLock<Box<Branch<'a, W>>>;

impl<'a, const W: usize> Branch<'a, W> {
    fn new(chunk: Chunk<'a, W>) -> Self {
        Self {
            chunk,
            below: OnceLock::new(),
        }
    }
    fn below(&self) -> Result<&Below<'a, W>, Error> {
        if let Some(below) = self.below.get() {
            return Ok(below);
        }
        let positions = 0..self.chunk.len;
        let below = Below {
            last: positions
                .clone()
                .map(|i| self.chunk.key(i))
                .collect::<Result<_, _>>()?,
            children: positions.map(|_| Child::new()).collect(),
        };
        Ok(self.below.get_or_init(|| below))
    }
    fn child(&self, store: &'a impl Objects, shape: Shape<W>, i: usize) -> Result<&Self, Error> {
        let child = &self.below()?.children[i];
        if let Some(child) = child.get() {
            return Ok(child);
        }
        let chunk = self.chunk.below(store, shape, i)?;
        Ok(child.get_or_init(|| Box::new(Self::new(chunk))))
    }
    /// See [`Chunk::lower`].
    fn lower(&self, key: &Key<W>) -> Result<usize, Error> {
        match self.chunk.level {
            0 => self.chunk.lower(key),
            _ => Ok(self.below()?.last.partition_point(|last| last < key)),
        }
    }
    /// Returns false once the callback has.
    fn scan(
        &self,
        store: &'a impl Objects,
        shape: Shape<W>,
        mut from: Option<&Key<W>>,
        each: &mut impl FnMut(Key<W>, &'a [u8]) -> Result<bool, Error>,
    ) -> Result<bool, Error> {
        let chunk = &self.chunk;
        let start = from.map_or(Ok(0), |key| self.lower(key))?;
        for i in start..chunk.len {
            let goes_on = match chunk.level {
                0 => each(chunk.key(i)?, chunk.value(i)?)?,
                // Only the first child can start before the key.
                _ => self
                    .child(store, shape, i)?
                    .scan(store, shape, from.take(), each)?,
            };
            if !goes_on {
                return Ok(false);
            }
        }
        Ok(true)
    }
}
impl<'a, S: Objects, const W: usize> Opened<'a, S, W> {
    pub fn new(store: &'a S, shape: Shape<W>, pin: Pin) -> Self {
        Self {
            store,
            shape,
            pin,
            root: OnceLock::new(),
        }
    }
    fn root(&self) -> Result<&Branch<'a, W>, Error> {
        if let Some(root) = self.root.get() {
            return Ok(root);
        }
        let chunk = Chunk::open(self.store.get(&self.pin)?, self.shape)?;
        Ok(self.root.get_or_init(|| Branch::new(chunk)))
    }
    /// The value stored under one key.
    pub fn get(&self, key: &Key<W>) -> Result<Option<&'a [u8]>, Error> {
        let mut at = self.root()?;
        loop {
            let i = at.lower(key)?;
            if i == at.chunk.len {
                return Ok(None);
            }
            if at.chunk.level == 0 {
                let is_found = at.chunk.key(i)? == *key;
                return is_found.then(|| at.chunk.value(i)).transpose();
            }
            at = at.child(self.store, self.shape, i)?;
        }
    }
    /// Visit entries from a key in order until the callback returns false.
    pub fn scan(
        &self,
        from: &Key<W>,
        mut each: impl FnMut(Key<W>, &'a [u8]) -> Result<bool, Error>,
    ) -> Result<(), Error> {
        self.root()?
            .scan(self.store, self.shape, Some(from), &mut each)?;
        Ok(())
    }
}
