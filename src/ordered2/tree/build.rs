//! Canonical construction from sorted entries.
use super::{
    chunk::{Entries, Link, MAX_ENTRIES},
    Key, Shape, WORDS,
};
use crate::{ordered2::store::Sink, Error, Pin};

/// One boundary per 32 entries on average.
const BOUNDARY_MASK: u64 = 31;

/// SplitMix64 finaliser. Not a security boundary: chunks also have a maximum.
fn mix(mut h: u64) -> u64 {
    h = h.wrapping_add(0x9e37_79b9_7f4a_7c15);
    h = (h ^ (h >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    h = (h ^ (h >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    h ^ (h >> 31)
}
/// Whether a chunk ends after this key. Values are ignored, so replacing a
/// value never moves a boundary.
fn boundary<const W: usize>(key: &Key<W>, level: u8) -> bool {
    let seed = u64::from(level) + 1;
    key.iter().fold(seed, |h, word| mix(h ^ word)) & BOUNDARY_MASK == 0
}

/// Streams sorted entries into canonical chunks at one level.
pub(super) struct Builder<const W: usize = WORDS> {
    shape: Shape<W>,
    level: u8,
    entries: Entries<W>,
    count: u64,
    links: Vec<Link<W>>,
}
impl<const W: usize> Builder<W> {
    pub fn new(shape: Shape<W>, level: u8) -> Self {
        Self {
            shape,
            level,
            entries: Entries::default(),
            count: 0,
            links: vec![],
        }
    }
    pub fn push(&mut self, sink: &mut impl Sink, key: Key<W>, value: &[u8]) -> Result<(), Error> {
        let below = match self.level {
            0 => 1,
            _ => Link::<W>::decode(key, value)?.count,
        };
        self.count = self.count.checked_add(below).ok_or(Error::Invalid)?;
        self.entries.push(key, value)?;
        if self.entries.len() == MAX_ENTRIES || boundary(&key, self.level) {
            self.flush(sink);
        }
        Ok(())
    }
    /// True between chunks.
    pub fn at_boundary(&self) -> bool {
        self.entries.len() == 0
    }
    pub fn flush(&mut self, sink: &mut impl Sink) {
        if let Some(last) = self.entries.last() {
            let pin = sink.put(self.entries.encode(self.shape, self.level));
            let count = std::mem::take(&mut self.count);
            self.links.push(Link { last, pin, count });
            self.entries.clear();
        }
    }
    pub fn finish(mut self, sink: &mut impl Sink) -> Vec<Link<W>> {
        self.flush(sink);
        self.links
    }
}
/// Build upper levels until one chunk remains.
pub(super) fn raise<const W: usize>(
    sink: &mut impl Sink,
    shape: Shape<W>,
    mut links: Vec<Link<W>>,
    mut level: u8,
) -> Result<Pin, Error> {
    while links.len() > 1 {
        level = level.checked_add(1).ok_or(Error::Limit)?;
        let mut b = Builder::new(shape, level);
        for link in &links {
            b.push(sink, link.last, &link.encode())?;
        }
        links = b.finish(sink);
    }
    Ok(match links.first() {
        Some(top) => top.pin,
        None => sink.put(Entries::default().encode(shape, 0)),
    })
}
/// Builds a complete map from strictly ascending entries. Only one unfinished
/// chunk and the references to finished ones are held here.
pub(crate) struct MapBuilder<const W: usize = WORDS> {
    leaves: Builder<W>,
    last: Option<Key<W>>,
}
impl<const W: usize> MapBuilder<W> {
    pub fn new(shape: Shape<W>) -> Self {
        Self {
            leaves: Builder::new(shape, 0),
            last: None,
        }
    }
    pub fn push(&mut self, sink: &mut impl Sink, key: Key<W>, value: &[u8]) -> Result<(), Error> {
        if self.last.is_some_and(|last| last >= key) {
            return Err(Error::Invalid);
        }
        self.last = Some(key);
        self.leaves.push(sink, key, value)
    }
    pub fn finish(self, sink: &mut impl Sink) -> Result<Pin, Error> {
        let shape = self.leaves.shape;
        let links = self.leaves.finish(sink);
        raise(sink, shape, links, 0)
    }
}
