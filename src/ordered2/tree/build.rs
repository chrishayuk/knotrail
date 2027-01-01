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
    /// The levels above, from below, if they are made along with the leaves.
    upper: Vec<Builder<W>>,
    rises: bool,
    last: Option<Key<W>>,
}
impl<const W: usize> MapBuilder<W> {
    pub fn new(shape: Shape<W>) -> Self {
        Self {
            leaves: Builder::new(shape, 0),
            upper: vec![],
            rises: false,
            last: None,
        }
    }
    /// One that gives an upper chunk to the sink as soon as all below it are made, and so
    /// holds one unfinished chunk of each level and no more. The chunks are the same. They
    /// come in another order, still children first.
    #[cfg(feature = "dense")]
    pub fn rising(shape: Shape<W>) -> Self {
        Self {
            rises: true,
            ..Self::new(shape)
        }
    }
    pub fn push(&mut self, sink: &mut impl Sink, key: Key<W>, value: &[u8]) -> Result<(), Error> {
        if self.last.is_some_and(|last| last >= key) {
            return Err(Error::Invalid);
        }
        self.last = Some(key);
        self.leaves.push(sink, key, value)?;
        match self.rises {
            true => self.rise(sink),
            false => Ok(()),
        }
    }
    /// Hand finished references to the level above.
    fn rise(&mut self, sink: &mut impl Sink) -> Result<(), Error> {
        for at in 0.. {
            let (lower, upper) = self.upper.split_at_mut(at);
            let below = lower.last_mut().unwrap_or(&mut self.leaves);
            // A level with one chunk is the top, so the next begins with the second.
            if below.links.len() < if upper.is_empty() { 2 } else { 1 } {
                break;
            }
            let links = std::mem::take(&mut below.links);
            if upper.is_empty() {
                let level = below.level.checked_add(1).ok_or(Error::Limit)?;
                let above = Builder::new(below.shape, level);
                self.upper.push(above);
            }
            for link in links {
                self.upper[at].push(sink, link.last, &link.encode())?;
            }
        }
        Ok(())
    }
    pub fn finish(self, sink: &mut impl Sink) -> Result<Pin, Error> {
        let (shape, mut level) = (self.leaves.shape, 0);
        let mut links = self.leaves.finish(sink);
        for mut above in self.upper {
            for link in links {
                above.push(sink, link.last, &link.encode())?;
            }
            level = above.level;
            links = above.finish(sink);
        }
        raise(sink, shape, links, level)
    }
}

#[cfg(all(test, feature = "dense"))]
mod tests {
    use super::*;
    use crate::{ordered2::schema::Map, pin};

    #[derive(Default)]
    struct Order(Vec<Pin>);
    impl Sink for Order {
        fn put(&mut self, bytes: Vec<u8>) -> Pin {
            self.0.push(pin(&bytes));
            pin(&bytes)
        }
    }
    /// Every size up to some hundred chunks, and one with three levels above the leaves.
    #[test]
    fn a_map_that_rises_has_the_same_chunks() {
        let shape = Map::Forward.shape();
        for many in (0..300).chain((300..9_000).step_by(97)).chain([120_000]) {
            let made = |mut map: MapBuilder| {
                let (mut sink, mut most) = (Order::default(), 0);
                for n in 0..many {
                    map.push(&mut sink, [n / 7 + 1, n % 7, 0], &[n as u8])
                        .unwrap();
                    let upper = map.upper.iter().map(|b| b.links.len());
                    most = most.max(map.leaves.links.len() + upper.sum::<usize>());
                }
                (map.finish(&mut sink).unwrap(), sink.0, most)
            };
            let (usual, rising) = (
                made(MapBuilder::new(shape)),
                made(MapBuilder::rising(shape)),
            );
            assert_eq!(usual.0, rising.0, "{many}");
            // At most the one of the top waits.
            assert!(rising.2 <= 1, "{many}");
            let sorted = |mut pins: Vec<Pin>| {
                pins.sort_unstable();
                pins
            };
            assert!(sorted(usual.1) == sorted(rising.1), "{many}");
        }
    }
}
