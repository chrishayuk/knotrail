//! Writing a segment block by block.
use super::{
    block::{self, Numbers},
    record::{ENOUGH, MOST},
    LONG, MAGIC,
};
use crate::{
    ordered2::{schema::Map, store::ByPin, wire::Writer},
    pin, Error, Pin,
};
use std::{
    collections::BTreeMap,
    io::{self, Write},
};

/// Chunks that wait for others of their map and level.
#[derive(Default)]
struct Waiting {
    objects: Vec<(Pin, Vec<u8>)>,
    entries: usize,
    bytes: usize,
}
/// Writes objects as they come. It holds a few unfinished blocks and 36 to 80 bytes for
/// each object, and never the objects of a whole graph.
pub(crate) struct DenseWriter<W> {
    out: W,
    at: u64,
    pins: Vec<Pin>,
    numbers: ByPin<u32>,
    blocks: Vec<(u64, u64)>,
    waiting: BTreeMap<(u8, u8), Waiting>,
    rest: Waiting,
}
impl Numbers for ByPin<u32> {
    fn number(&self, id: &Pin) -> Option<usize> {
        self.get(id).map(|n| *n as usize)
    }
}
impl<W: Write> DenseWriter<W> {
    pub fn new(mut out: W) -> io::Result<Self> {
        out.write_all(MAGIC)?;
        Ok(Self {
            out,
            at: MAGIC.len() as u64,
            pins: vec![],
            numbers: ByPin::default(),
            blocks: vec![],
            waiting: BTreeMap::new(),
            rest: Waiting::default(),
        })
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
        self.numbers.contains_key(id) || waiting.any(|w| w.objects.iter().any(|o| o.0 == *id))
    }
    fn flush(&mut self, map: Map, level: u8) -> io::Result<()> {
        let Some(waiting) = self.waiting.remove(&(map as u8, level)) else {
            return Ok(());
        };
        if let Some(below) = level.checked_sub(1) {
            // What these chunks name can still wait itself.
            self.flush(map, below)?;
        }
        let bodies: Vec<_> = waiting.objects.iter().map(|o| &o.1[..]).collect();
        let made = block::chunks(&bodies, (map, level), &self.numbers);
        // **Only what was read back is written in this form.** Anything unusual, such as a
        // chunk that somebody forged, stays as it is.
        let made = made.ok().filter(|made| self.gives(made, &bodies));
        let made = made.unwrap_or_else(|| block::plain(&bodies));
        self.add(&made, waiting.objects.iter().map(|o| o.0))
    }
    fn gives(&self, made: &[u8], bodies: &[&[u8]]) -> bool {
        let mut left = bodies.iter();
        let named = |n: usize| self.pins.get(n).copied();
        let read = block::read(made, &named, |bytes| match left.next() {
            Some(body) if **body == bytes => Ok(()),
            _ => Err(Error::Invalid),
        });
        read.is_ok() && left.next().is_none()
    }
    fn flush_rest(&mut self) -> io::Result<()> {
        let rest = std::mem::take(&mut self.rest).objects;
        for part in rest.chunks(ENOUGH) {
            let bodies: Vec<_> = part.iter().map(|o| &o.1[..]).collect();
            self.add(&block::plain(&bodies), part.iter().map(|o| o.0))?;
        }
        Ok(())
    }
    fn add(&mut self, block: &[u8], ids: impl Iterator<Item = Pin>) -> io::Result<()> {
        self.blocks.push((self.pins.len() as u64, self.at));
        for id in ids {
            let number = u32::try_from(self.pins.len()).map_err(io::Error::other)?;
            if self.numbers.insert(id, number).is_some() {
                return Err(io::Error::other("an object was given twice"));
            }
            self.pins.push(id);
        }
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
        let mut order: Vec<u32> = (0..self.pins.len() as u32).collect();
        order.sort_unstable_by_key(|n| self.pins[*n as usize]);
        let mut w = Writer::new();
        self.pins.iter().for_each(|pin| w.raw(pin));
        order.iter().for_each(|n| w.u32(*n));
        for (first, at) in &self.blocks {
            w.u64(*first);
            w.u64(*at);
        }
        let end = self.at + (w.len() + super::FOOT) as u64;
        for number in [
            self.pins.len() as u64,
            self.blocks.len() as u64,
            self.at,
            end,
        ] {
            w.u64(number);
        }
        w.raw(MAGIC);
        let directory = w.finish();
        self.out.write_all(&directory)?;
        Ok((pin(&directory), end))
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
