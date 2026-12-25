//! Canonical construction from sorted entries.
use super::{
    chunk::{Chunk, Entries, Link, MAX_ENTRIES},
    Key, Shape,
};
use crate::{
    ordered2::store::{Objects, Stage},
    snapshot::{Error, Pin},
};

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
fn boundary(key: &Key, level: u8) -> bool {
    let seed = u64::from(level) + 1;
    key.iter().fold(seed, |h, word| mix(h ^ word)) & BOUNDARY_MASK == 0
}

/// Streams sorted entries into canonical chunks at one level.
pub(super) struct Builder {
    shape: Shape,
    level: u8,
    entries: Entries,
    count: u64,
    links: Vec<Link>,
}
impl Builder {
    pub fn new(shape: Shape, level: u8) -> Self {
        Self {
            shape,
            level,
            entries: Entries::default(),
            count: 0,
            links: vec![],
        }
    }
    pub fn push(&mut self, stage: &mut Stage, key: Key, value: &[u8]) -> Result<(), Error> {
        self.count += match self.level {
            0 => 1,
            _ => Link::decode(key, value)?.count,
        };
        self.entries.push(key, value)?;
        if self.entries.len() == MAX_ENTRIES || boundary(&key, self.level) {
            self.flush(stage);
        }
        Ok(())
    }
    /// True between chunks.
    pub fn at_boundary(&self) -> bool {
        self.entries.len() == 0
    }
    pub fn flush(&mut self, stage: &mut Stage) {
        if let Some(last) = self.entries.last() {
            let pin = stage.put(self.entries.encode(self.shape, self.level));
            let count = std::mem::take(&mut self.count);
            self.links.push(Link { last, pin, count });
            self.entries.clear();
        }
    }
    pub fn finish(mut self, stage: &mut Stage) -> Vec<Link> {
        self.flush(stage);
        self.links
    }
}
/// Build upper levels until one chunk remains, then drop redundant parents.
pub(super) fn raise(
    stage: &mut Stage,
    shape: Shape,
    mut links: Vec<Link>,
    mut level: u8,
) -> Result<Pin, Error> {
    while links.len() > 1 {
        level = level.checked_add(1).ok_or(Error::Limit)?;
        let mut b = Builder::new(shape, level);
        for link in &links {
            b.push(stage, link.last, &link.encode())?;
        }
        links = b.finish(stage);
    }
    let Some(top) = links.first() else {
        return Ok(stage.put(Entries::default().encode(shape, 0)));
    };
    let mut root = top.pin;
    loop {
        let c = Chunk::open(stage.get(&root)?, shape)?;
        if c.level == 0 || c.len > 1 {
            return Ok(root);
        }
        root = c.link(0)?.pin;
    }
}
/// Build a complete map from strictly ascending entries.
pub(crate) fn build<V: AsRef<[u8]>>(
    stage: &mut Stage,
    shape: Shape,
    entries: impl IntoIterator<Item = (Key, V)>,
) -> Result<Pin, Error> {
    let mut b = Builder::new(shape, 0);
    let mut last = None;
    for (key, value) in entries {
        if last.is_some_and(|k| k >= key) {
            return Err(Error::Invalid);
        }
        last = Some(key);
        b.push(stage, key, value.as_ref())?;
    }
    let links = b.finish(stage);
    raise(stage, shape, links, 0)
}
