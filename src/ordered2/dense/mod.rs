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
//! **This is an experiment and no repository writes it yet.**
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
mod block;
mod column;
#[cfg(feature = "dense")]
pub mod lab;
mod record;
#[cfg(test)]
mod tests;

use super::{
    schema::Map,
    segment::{self, Verify},
    store::ByPin,
    wire::{Reader, Writer, PIN, WORD},
};
use crate::{pin, Error, Pin};
use record::{ENOUGH, MOST};
use std::{
    collections::BTreeMap,
    io::{self, Write},
    num::NonZero,
    sync::atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed},
    thread,
};

const MAGIC: &[u8; 8] = b"KTSEG004";
const FOOT: usize = 4 * WORD + MAGIC.len();
const NUMBER: usize = 4;
const PLACE: usize = 2 * WORD;
/// A block ends when its chunks have so many bytes, however few entries that is. Reading
/// one object makes its whole block again.
const LONG: usize = 64 << 10;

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
impl block::Numbers for ByPin<u32> {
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
        let end = self.at + (w.len() + FOOT) as u64;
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

/// A segment that was opened. The bytes can be a mapped file.
pub(crate) struct Dense<'b> {
    bytes: &'b [u8],
    objects: usize,
    blocks: usize,
    /// Where the directory begins.
    start: usize,
}
impl<'b> Dense<'b> {
    /// Check the directory against its pin, and with [`Verify::Now`] every object too.
    pub fn open(bytes: &'b [u8], expected: Pin, verify: Verify) -> Result<Self, Error> {
        let foot = bytes.len().checked_sub(FOOT).ok_or(Error::Damaged)?;
        let mut r = Reader::new(&bytes[foot..]);
        let (objects, blocks) = (r.size()?, r.size()?);
        let (start, end) = (r.size()?, r.size()?);
        let is_ours = r.rest() == MAGIC && bytes.starts_with(MAGIC);
        let size = objects.checked_mul(PIN + NUMBER);
        let size = size.and_then(|n| n.checked_add(blocks.checked_mul(PLACE)?));
        let fits = start >= MAGIC.len() && size.and_then(|n| n.checked_add(start)) == Some(foot);
        // Without a directory that has the pin, nothing tells another format from damage.
        if !is_ours || !fits || end != bytes.len() || pin(&bytes[start..]) != expected {
            return Err(Error::Damaged);
        }
        let dense = Self {
            bytes,
            objects,
            blocks,
            start,
        };
        dense.check_directory()?;
        if verify == Verify::Now {
            dense.verify(thread::available_parallelism().map_or(1, NonZero::get))?;
        }
        Ok(dense)
    }
    pub fn len(&self) -> usize {
        self.objects
    }
    fn id(&self, number: usize) -> Option<Pin> {
        if number >= self.objects {
            return None;
        }
        let at = self.start + PIN * number;
        self.bytes[at..].first_chunk().copied()
    }
    /// Number of the object at a place in the order of digests.
    fn ordered(&self, place: usize) -> Option<usize> {
        let at = self.start + PIN * self.objects + NUMBER * place;
        let number = u32::from_le_bytes(*self.bytes.get(at..)?.first_chunk()?);
        Some(number as usize)
    }
    /// First object and position of a block. The one after the last ends everything.
    fn block(&self, i: usize) -> Result<(usize, usize), Error> {
        if i == self.blocks {
            return Ok((self.objects, self.start));
        }
        let at = self.start + (PIN + NUMBER) * self.objects + PLACE * i;
        let mut r = Reader::new(&self.bytes[at..]);
        Ok((r.size()?, r.size()?))
    }
    /// The digest covers the directory, so this refuses only what somebody made on purpose.
    fn check_directory(&self) -> Result<(), Error> {
        let mut last = None;
        for place in 0..self.objects {
            let id = self.ordered(place).and_then(|n| self.id(n));
            if id.is_none() || last >= id {
                return Err(Error::Invalid);
            }
            last = id;
        }
        let mut before = (0, MAGIC.len());
        if self.block(0)? != before {
            return Err(Error::Invalid);
        }
        for i in 1..=self.blocks {
            let next = self.block(i)?;
            if next.0 <= before.0 || next.1 <= before.1 {
                return Err(Error::Invalid);
            }
            before = next;
        }
        Ok(())
    }
    /// Give each object of a block to `each`, after its digest was compared.
    fn read_block(
        &self,
        i: usize,
        mut each: impl FnMut(Pin, Vec<u8>) -> Result<(), Error>,
    ) -> Result<(), Error> {
        let ((mut number, start), (next, end)) = (self.block(i)?, self.block(i + 1)?);
        block::read(&self.bytes[start..end], &|n| self.id(n), |bytes| {
            let id = self.id(number).filter(|_| number < next);
            number += 1;
            match id {
                Some(id) if pin(&bytes) == id => each(id, bytes),
                _ => Err(Error::Damaged),
            }
        })?;
        (number == next).then_some(()).ok_or(Error::Damaged)
    }
    /// The bytes of an object, or None if it is not here.
    pub fn read(&self, id: &Pin) -> Result<Option<Vec<u8>>, Error> {
        let entry = |place| {
            let pin = self.ordered(place).and_then(|n| self.id(n));
            let pin = pin.ok_or(Error::Invalid)?;
            // The search looks at the digest only.
            Ok::<_, Error>(segment::Entry {
                pin,
                offset: 0,
                len: 0,
            })
        };
        let Some((place, _)) = segment::search(self.objects, id, entry)? else {
            return Ok(None);
        };
        let number = self.ordered(place).ok_or(Error::Invalid)?;
        let (mut low, mut high) = (0, self.blocks);
        while high - low > 1 {
            let middle = low + (high - low) / 2;
            match self.block(middle)?.0 <= number {
                true => low = middle,
                false => high = middle,
            }
        }
        let mut found = None;
        self.read_block(low, |pin, bytes| {
            if pin == *id {
                found = Some(bytes);
            }
            Ok(())
        })?;
        found.map(Some).ok_or(Error::Damaged)
    }
    /// Every object in the order in which it was written. Only one block is held.
    pub fn each(
        &self,
        mut each: impl FnMut(Pin, Vec<u8>) -> Result<(), Error>,
    ) -> Result<(), Error> {
        (0..self.blocks).try_for_each(|i| self.read_block(i, &mut each))
    }
    /// Make every object again and compare its digest, on so many threads. Blocks do not
    /// depend on each other.
    pub fn verify(&self, threads: usize) -> Result<(), Error> {
        /// Blocks that a thread takes at once.
        const SHARE: usize = 64;
        let (next, is_bad) = (AtomicUsize::new(0), AtomicBool::new(false));
        let work = || {
            while !is_bad.load(Relaxed) {
                let from = next.fetch_add(SHARE, Relaxed);
                if from >= self.blocks {
                    return;
                }
                for i in from..self.blocks.min(from + SHARE) {
                    if self.read_block(i, |_, _| Ok(())).is_err() {
                        is_bad.store(true, Relaxed);
                    }
                }
            }
        };
        let others = threads.clamp(1, self.blocks.div_ceil(SHARE).max(1)) - 1;
        thread::scope(|scope| {
            (0..others).for_each(|_| _ = thread::Builder::new().spawn_scoped(scope, work));
            work();
        });
        // Found in order again, so that the answer does not depend on the threads.
        match is_bad.load(Relaxed) {
            true => self.each(|_, _| Ok(())).and(Err(Error::Damaged)),
            false => Ok(()),
        }
    }
}
