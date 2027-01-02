//! Writing a segment block by block.
#[cfg(feature = "dense")]
use super::block::Numbers;
#[cfg(feature = "dense")]
use super::{
    super::store::ByPin,
    changed::{is_below, DEEPEST, WORTH, WORTH_AGAIN},
    delta,
};
use super::{
    block,
    column::{Lookup, Places},
    names::Names,
    record::{ENOUGH, MOST},
    table, LONG, MAGIC, PLACED_MAGIC,
};
use crate::{ordered2::schema::Map, Error, Pin};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    io::{self, Write},
    sync::Arc,
};

/// Chunks that wait for others of their map and level.
#[derive(Default)]
struct Waiting {
    objects: Vec<(Pin, Vec<u8>)>,
    entries: usize,
    bytes: usize,
}
/// Writes objects as they come. It holds a few unfinished blocks and 38 to 43 bytes for
/// each object, and never the objects of a whole graph.
pub(crate) struct DenseWriter<W> {
    out: W,
    at: u64,
    names: Names,
    blocks: Vec<(u64, u64)>,
    waiting: BTreeMap<(u8, u8), Waiting>,
    rest: Waiting,
    /// Chunks that are written as changes. They have their numbers already.
    #[cfg(feature = "dense")]
    later: Changes,
    /// The table of places, ascending and each once. Empty if the pack has none. The packs
    /// of one compaction share it.
    places: Arc<Lookup>,
}
/// See [`DenseWriter::put_change`].
#[cfg(feature = "dense")]
#[derive(Default)]
struct Changes {
    /// How far back the base is, the steps, and the tag of the map.
    waiting: Vec<(usize, Vec<u8>, u8)>,
    bytes: usize,
    /// For every change, the whole chunk that its chain begins with, and its depth.
    chains: ByPin<(Pin, u8)>,
    /// How many rest on a whole chunk, directly or not.
    resting: ByPin<u8>,
}
/// So many changes rest on one whole chunk at most. They are gone if that is damaged.
#[cfg(feature = "dense")]
const RESTING: u8 = 64;
/// The table of places that the packs of one compaction share, of these values in any
/// order and with repeats. It is sorted and made once.
pub(crate) fn table_of(mut places: Vec<u64>) -> io::Result<Arc<Lookup>> {
    places.sort_unstable();
    places.dedup();
    places.shrink_to_fit();
    if u32::try_from(places.len()).is_err() {
        return Err(io::Error::other("more places than a table can have"));
    }
    Ok(Arc::new(Lookup::new(places)))
}
impl<W: Write> DenseWriter<W> {
    pub fn new(out: W) -> io::Result<Self> {
        Self::placed(out, Arc::default())
    }
    /// One whose pack has this table of places, if it has any, from [`table_of`]. Columns
    /// can then name them by where they stand. Without places the pack is the same as from
    /// [`Self::new`].
    pub fn placed(mut out: W, places: Arc<Lookup>) -> io::Result<Self> {
        out.write_all(if places.is_empty() {
            MAGIC
        } else {
            PLACED_MAGIC
        })?;
        Ok(Self {
            places,
            out,
            at: MAGIC.len() as u64,
            names: Names::default(),
            blocks: vec![],
            waiting: BTreeMap::new(),
            rest: Waiting::default(),
            #[cfg(feature = "dense")]
            later: Changes::default(),
        })
    }
    /// The chunk to write a change against, if this one is its nearest relative: itself, or
    /// the beginning of its chain if that is full.
    #[cfg(feature = "dense")]
    pub fn base(&self, near: &Pin) -> Pin {
        match self.later.chains.get(near) {
            Some((first, DEEPEST)) => *first,
            _ => *near,
        }
    }
    /// Add a chunk as what differs from one that was given before, as [`DenseWriter::base`]
    /// says. Whether that was done. If not, it has to be given to [`DenseWriter::put`].
    #[cfg(feature = "dense")]
    pub fn put_change(
        &mut self,
        (id, bytes): (Pin, &[u8]),
        (near, base, old): (&Pin, &Pin, &[u8]),
    ) -> io::Result<bool> {
        let Some((map, level)) = block::place(bytes) else {
            return Ok(false);
        };
        if let Some(below) = level.checked_sub(1) {
            // Whatever it names has a number then.
            self.flush(map, below)?;
        }
        if self.number(base).is_none() {
            self.flush(map, level)?;
        }
        let Some(before) = self.number(base) else {
            return Ok(false);
        };
        let worth = match near == base {
            true => WORTH,
            false => WORTH_AGAIN,
        };
        let steps = delta::between(old, bytes, &self.names);
        let is_short = |steps: &Vec<u8>| is_below(steps.len(), worth, bytes);
        let Some(steps) = steps.filter(is_short) else {
            return Ok(false);
        };
        // **Only what was made again is written in this form.**
        let named = |n: usize| self.names.get(n);
        if delta::apply(old, &steps, &named).as_deref() != Ok(bytes) {
            return Ok(false);
        }
        let (first, depth) = match self.later.chains.get(base) {
            Some((first, depth)) => (*first, depth + 1),
            None => (*base, 1),
        };
        let resting = self.later.resting.entry(first).or_default();
        if *resting == RESTING {
            return Ok(false);
        }
        *resting += 1;
        self.later.chains.insert(id, (first, depth));
        let back = self.names.len() - before;
        self.later.bytes += steps.len();
        self.later.waiting.push((back, steps, map.shape().tag));
        self.name(id)?;
        if self.later.waiting.len() == block::CHANGES || self.later.bytes >= LONG {
            self.flush_changes()?;
        }
        Ok(true)
    }
    #[cfg(feature = "dense")]
    fn number(&self, id: &Pin) -> Option<usize> {
        self.names.number(id)
    }
    /// They have the last numbers, so nothing else is written before them.
    #[cfg(feature = "dense")]
    fn flush_changes(&mut self) -> io::Result<()> {
        let waiting = std::mem::take(&mut self.later.waiting);
        self.later.bytes = 0;
        let Some((.., tag)) = waiting.first() else {
            return Ok(());
        };
        let is_one = waiting.iter().all(|(.., is)| is == tag);
        let all = waiting
            .iter()
            .map(|(back, steps, _)| block::Later { back: *back, steps });
        let block = block::later(&all.collect::<Vec<_>>(), if is_one { *tag } else { 0 });
        self.write(&block, self.names.len() - waiting.len())
    }
    /// Add an object under its digest. Give each once, and children before what names them,
    /// since a child that is not known yet costs its whole digest.
    pub fn put(&mut self, id: Pin, bytes: &[u8]) -> io::Result<()> {
        let place = block::place(bytes).and_then(|(map, level)| {
            let entries = block::len(bytes, map)?;
            (1..=MOST)
                .contains(&entries)
                .then_some((map, level, entries))
        });
        let Some((map, level, entries)) = place else {
            self.rest.objects.push((id, bytes.to_vec()));
            self.rest.bytes += bytes.len();
            if self.rest.bytes >= LONG {
                self.flush_rest()?;
            }
            return Ok(());
        };
        let key = (map as u8, level);
        let is_full = |w: &Waiting| w.entries + entries > MOST;
        if self.waiting.get(&key).is_some_and(is_full) {
            self.flush(map, level)?;
        }
        let waiting = self.waiting.entry(key).or_default();
        waiting.objects.push((id, bytes.to_vec()));
        waiting.entries += entries;
        waiting.bytes += bytes.len();
        if waiting.entries >= ENOUGH || waiting.bytes >= LONG {
            self.flush(map, level)?;
        }
        Ok(())
    }
    /// Whether it was given this object.
    #[cfg(feature = "dense")]
    pub fn has(&self, id: &Pin) -> bool {
        let mut waiting = self.waiting.values().chain([&self.rest]);
        self.names.number(id).is_some() || waiting.any(|w| w.objects.iter().any(|o| o.0 == *id))
    }
    fn flush(&mut self, map: Map, level: u8) -> io::Result<()> {
        let Some(waiting) = self.waiting.remove(&(map as u8, level)) else {
            return Ok(());
        };
        if let Some(below) = level.checked_sub(1) {
            // What these chunks name can still wait itself.
            self.flush(map, below)?;
        }
        #[cfg(feature = "dense")]
        self.flush_changes()?;
        let bodies: Vec<_> = waiting.objects.iter().map(|o| &o.1[..]).collect();
        let places = (!self.places.is_empty()).then_some(&*self.places);
        let made = block::chunks(&bodies, (map, level), &self.names, places);
        // **Only what was read back is written in this form.** Anything unusual, such as a
        // chunk that somebody forged, stays as it is.
        let made = made.ok().filter(|made| self.gives(made, &bodies));
        let made = made.unwrap_or_else(|| block::plain(&bodies));
        self.add(&made, waiting.objects.iter().map(|o| o.0))
    }
    fn gives(&self, made: &[u8], bodies: &[&[u8]]) -> bool {
        let mut left = bodies.iter();
        let named = |n: usize| self.names.get(n);
        let places = (!self.places.is_empty()).then_some(self.places.places() as &dyn Places);
        let read = block::read((made, bodies.len()), &named, places, |bytes| {
            match left.next() {
                Some(body) if **body == bytes => Ok(()),
                _ => Err(Error::Invalid),
            }
        });
        read.is_ok() && left.next().is_none()
    }
    fn flush_rest(&mut self) -> io::Result<()> {
        #[cfg(feature = "dense")]
        self.flush_changes()?;
        let rest = std::mem::take(&mut self.rest).objects;
        for part in rest.chunks(ENOUGH) {
            let bodies: Vec<_> = part.iter().map(|o| &o.1[..]).collect();
            self.add(&block::plain(&bodies), part.iter().map(|o| o.0))?;
        }
        Ok(())
    }
    fn add(&mut self, block: &[u8], ids: impl Iterator<Item = Pin>) -> io::Result<()> {
        let first = self.names.len();
        ids.into_iter().try_for_each(|id| self.name(id))?;
        self.write(block, first)
    }
    /// Give an object the next number.
    fn name(&mut self, id: Pin) -> io::Result<()> {
        match self.names.push(id) {
            true => Ok(()),
            false => Err(io::Error::other(
                "an object was given twice, or there are too many",
            )),
        }
    }
    fn write(&mut self, block: &[u8], first: usize) -> io::Result<()> {
        self.blocks.push((first as u64, self.at));
        self.at += block.len() as u64;
        self.out.write_all(block)
    }
    /// Write what waits and the directory. Returns the pin of the segment and its length.
    pub fn finish(mut self) -> io::Result<(Pin, u64)> {
        for map in Map::ALL {
            let levels = self.waiting.keys().filter(|k| k.0 == map as u8);
            for level in levels.map(|k| k.1).collect::<Vec<_>>() {
                self.flush(map, level)?;
            }
        }
        self.flush_rest()?;
        // Written as it is made, since it is large where the graph is.
        let objects = self.names.len() as u64;
        let mut directory = Directory::default();
        for pin in self.names.iter() {
            directory.put(&mut self.out, pin)?;
        }
        for number in self.names.ascending() {
            directory.put(&mut self.out, &number.to_le_bytes())?;
        }
        for (first, at) in &self.blocks {
            directory.put(&mut self.out, &first.to_le_bytes())?;
            directory.put(&mut self.out, &at.to_le_bytes())?;
        }
        let end;
        if self.places.is_empty() {
            end = self.at + directory.len + super::FOOT as u64;
            for number in [objects, self.blocks.len() as u64, self.at, end] {
                directory.put(&mut self.out, &number.to_le_bytes())?;
            }
            directory.put(&mut self.out, MAGIC)?;
        } else {
            let at = self.at + directory.len;
            directory.put(&mut self.out, &table::write(self.places.places()))?;
            end = self.at + directory.len + super::PLACED_FOOT as u64;
            let count = self.places.places().len() as u64;
            for number in [objects, self.blocks.len() as u64, self.at, count, at, end] {
                directory.put(&mut self.out, &number.to_le_bytes())?;
            }
            directory.put(&mut self.out, PLACED_MAGIC)?;
        }
        Ok((directory.finish(&mut self.out)?, end))
    }
}
/// What is at the end of a pack, on its way out.
#[derive(Default)]
struct Directory {
    waiting: Vec<u8>,
    hash: Sha256,
    len: u64,
}
impl Directory {
    fn put(&mut self, out: &mut impl Write, bytes: &[u8]) -> io::Result<()> {
        self.len += bytes.len() as u64;
        self.waiting.extend_from_slice(bytes);
        match self.waiting.len() >= LONG {
            true => self.flush(out),
            false => Ok(()),
        }
    }
    fn flush(&mut self, out: &mut impl Write) -> io::Result<()> {
        self.hash.update(&self.waiting);
        out.write_all(&self.waiting)?;
        self.waiting.clear();
        Ok(())
    }
    /// Its digest, which names the pack.
    fn finish(mut self, out: &mut impl Write) -> io::Result<Pin> {
        self.flush(out)?;
        Ok(self.hash.finalize().into())
    }
}
/// The map that a chunk is a part of. None for anything else.
#[cfg(feature = "dense")]
pub(crate) fn map_of(bytes: &[u8]) -> Option<Map> {
    block::place(bytes).map(|(map, _)| map)
}
/// How far above the leaves of its map an object is: 0 for a leaf and for whatever is no
/// chunk. Those with a lower number come first, see [`DenseWriter::put`].
#[cfg(feature = "dense")]
pub(crate) fn level(bytes: &[u8]) -> u8 {
    block::place(bytes).map_or(0, |(_, level)| level)
}
