//! Remembers the chunks of one pinned map that lookups opened.
use super::{chunk::Chunk, Key, Shape};
use crate::{
    ordered2::store::Objects,
    snapshot::{Error, Pin},
};
use std::sync::OnceLock;

/// One pinned map for repeated lookups. Every chunk is opened and checked
/// once, when a lookup first needs it. Chunks are borrowed views, not copies.
/// Everything here can be rebuilt from the root.
pub(crate) struct Opened<'a, S> {
    store: &'a S,
    shape: Shape,
    pin: Pin,
    root: OnceLock<Branch<'a>>,
}
/// A chunk with those of its children that were needed so far.
struct Branch<'a> {
    chunk: Chunk<'a>,
    below: OnceLock<Box<[Child<'a>]>>,
}
/// Boxed, so that a parent with one opened child stays small.
type Child<'a> = OnceLock<Box<Branch<'a>>>;

impl<'a> Branch<'a> {
    fn new(chunk: Chunk<'a>) -> Self {
        Self {
            chunk,
            below: OnceLock::new(),
        }
    }
    fn child(&self, store: &'a impl Objects, shape: Shape, i: usize) -> Result<&Self, Error> {
        let below = self
            .below
            .get_or_init(|| (0..self.chunk.len).map(|_| Child::new()).collect());
        if let Some(child) = below[i].get() {
            return Ok(child);
        }
        let chunk = self.chunk.below(store, shape, i)?;
        Ok(below[i].get_or_init(|| Box::new(Self::new(chunk))))
    }
    /// Returns false once the callback has.
    fn scan(
        &self,
        store: &'a impl Objects,
        shape: Shape,
        mut from: Option<&Key>,
        each: &mut impl FnMut(Key, &'a [u8]) -> Result<bool, Error>,
    ) -> Result<bool, Error> {
        let chunk = &self.chunk;
        let start = from.map_or(Ok(0), |key| chunk.lower(key))?;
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
impl<'a, S: Objects> Opened<'a, S> {
    pub fn new(store: &'a S, shape: Shape, pin: Pin) -> Self {
        Self {
            store,
            shape,
            pin,
            root: OnceLock::new(),
        }
    }
    fn root(&self) -> Result<&Branch<'a>, Error> {
        if let Some(root) = self.root.get() {
            return Ok(root);
        }
        let chunk = Chunk::open(self.store.get(&self.pin)?, self.shape)?;
        Ok(self.root.get_or_init(|| Branch::new(chunk)))
    }
    /// The value stored under one key.
    pub fn get(&self, key: &Key) -> Result<Option<&'a [u8]>, Error> {
        let mut at = self.root()?;
        loop {
            let i = at.chunk.lower(key)?;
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
        from: &Key,
        mut each: impl FnMut(Key, &'a [u8]) -> Result<bool, Error>,
    ) -> Result<(), Error> {
        self.root()?
            .scan(self.store, self.shape, Some(from), &mut each)?;
        Ok(())
    }
}
