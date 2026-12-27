//! Point lookup, ordered scans and reachability.
use super::{
    chunk::{Chunk, Link},
    Key, Shape, WORDS,
};
use crate::{ordered2::store::Objects, Error, Pin};
use std::collections::{HashSet, VecDeque};

/// Position on one level of a tree, moving forward chunk by chunk.
pub(super) struct Cursor<'a, S, const W: usize = WORDS> {
    store: &'a S,
    shape: Shape<W>,
    level: u8,
    root: Chunk<'a, W>,
    path: Vec<(Chunk<'a, W>, usize)>,
    pub chunk: Chunk<'a, W>,
}
impl<'a, S: Objects, const W: usize> Cursor<'a, S, W> {
    pub fn new(store: &'a S, shape: Shape<W>, root: &Pin, level: u8) -> Result<Self, Error> {
        let root = Chunk::open(store.get(root)?, shape)?;
        Ok(Self {
            store,
            shape,
            level,
            root,
            path: vec![],
            chunk: root,
        })
    }
    /// Move to the first chunk that can hold the key, or else the last chunk.
    pub fn seek(&mut self, key: &Key<W>) -> Result<(), Error> {
        self.path.clear();
        self.chunk = self.root;
        while self.chunk.level > self.level {
            self.descend(self.chunk.lower(key)?.min(self.chunk.len - 1))?;
        }
        Ok(())
    }
    fn descend(&mut self, i: usize) -> Result<(), Error> {
        let child = self.chunk.below(self.store, self.shape, i)?;
        self.path.push((self.chunk, i));
        self.chunk = child;
        Ok(())
    }
    pub fn is_last(&self) -> bool {
        self.path.iter().all(|(c, i)| i + 1 == c.len)
    }
    pub fn advance(&mut self) -> Result<bool, Error> {
        while let Some((c, i)) = self.path.pop() {
            if i + 1 < c.len {
                self.chunk = c;
                self.descend(i + 1)?;
                while self.chunk.level > self.level {
                    self.descend(0)?;
                }
                return Ok(true);
            }
        }
        Ok(false)
    }
    /// The parent's reference to this chunk. The root has none.
    pub fn link(&self) -> Result<Option<Link<W>>, Error> {
        self.path.last().map(|(c, i)| c.link(*i)).transpose()
    }
}
/// The value stored under one key.
pub(crate) fn get<'a, const W: usize>(
    store: &'a impl Objects,
    shape: Shape<W>,
    root: &Pin,
    key: &Key<W>,
) -> Result<Option<&'a [u8]>, Error> {
    let mut c = Chunk::open(store.get(root)?, shape)?;
    loop {
        let i = c.lower(key)?;
        if i == c.len {
            return Ok(None);
        }
        if c.level == 0 {
            return if c.key(i)? == *key {
                c.value(i).map(Some)
            } else {
                Ok(None)
            };
        }
        c = c.below(store, shape, i)?;
    }
}
/// Number of entries, read from the root alone.
pub(crate) fn count<const W: usize>(
    store: &impl Objects,
    shape: Shape<W>,
    root: &Pin,
) -> Result<u64, Error> {
    Chunk::open(store.get(root)?, shape)?.total()
}
/// Entries in order, one whenever the caller asks, so that two maps can be read
/// side by side.
pub(crate) struct Entries<'a, S, const W: usize = WORDS> {
    at: Cursor<'a, S, W>,
    next: usize,
}
impl<'a, S: Objects, const W: usize> Entries<'a, S, W> {
    pub fn new(store: &'a S, shape: Shape<W>, root: &Pin, from: &Key<W>) -> Result<Self, Error> {
        let mut at = Cursor::new(store, shape, root, 0)?;
        at.seek(from)?;
        let next = at.chunk.lower(from)?;
        Ok(Self { at, next })
    }
    /// None at the end, and again whenever asked after it.
    pub fn next(&mut self) -> Result<Option<(Key<W>, &'a [u8])>, Error> {
        while self.next >= self.at.chunk.len {
            if !self.at.advance()? {
                return Ok(None);
            }
            self.next = 0;
        }
        let i = self.next;
        self.next += 1;
        Ok(Some((self.at.chunk.key(i)?, self.at.chunk.value(i)?)))
    }
}
/// Visit entries from a key in order until the callback returns false.
pub(crate) fn scan<'a, S: Objects, const W: usize>(
    store: &'a S,
    shape: Shape<W>,
    root: &Pin,
    from: &Key<W>,
    mut each: impl FnMut(Key<W>, &'a [u8]) -> Result<bool, Error>,
) -> Result<(), Error> {
    let mut entries = Entries::new(store, shape, root, from)?;
    while let Some((key, value)) = entries.next()? {
        if !each(key, value)? {
            break;
        }
    }
    Ok(())
}
/// Name every chunk below a root, upper levels first and each level in key
/// order. Leaves are named without being read, so what is named as a leaf may
/// be anything. Only chunks above the leaves count as walked, and whatever is
/// below one of those is skipped the next time.
pub(crate) fn reach<const W: usize>(
    store: &impl Objects,
    shape: Shape<W>,
    root: &Pin,
    walked: &mut HashSet<Pin>,
    mut name: impl FnMut(Pin),
) -> Result<(), Error> {
    name(*root);
    if !walked.insert(*root) {
        return Ok(());
    }
    let mut todo = VecDeque::from([Chunk::open(store.get(root)?, shape)?]);
    while let Some(c) = todo.pop_front() {
        let Some(below) = c.level.checked_sub(1) else {
            continue;
        };
        for i in 0..c.len {
            let link = c.link(i)?;
            name(link.pin);
            if below > 0 && walked.insert(link.pin) {
                todo.push_back(Chunk::child(store, &link, shape, below)?);
            }
        }
    }
    Ok(())
}
