//! How evidence is laid out in bytes, and the digests that protect it.
use super::Codec;
use crate::{
    compute::evidence::{ByOccurrence, Evidence},
    ordered2::wire::{Reader, Writer},
    snapshot::{Error, Pin},
};
use sha2::{Digest, Sha256};
use std::sync::Arc;

/// Leads the digest of a tick.
const TICK: &[u8] = b"knotrail.compute.tick.1";
/// Leads the digest of a result.
pub const RESULT: &[u8] = b"knotrail.compute.result.1";
/// The digest of no ticks.
pub const START: Pin = [0; 32];

/// A session or an evolution. Neither passes for the other.
pub struct Kind {
    /// Everything in one piece, up to version 0.4.
    whole: &'static [u8],
    /// The same, ending with withdrawals. Versions before 0.3 would ignore
    /// those and give wrong results, so they have to refuse it.
    withdrawn: &'static [u8],
    /// Ticks in rows of their own. Older versions refuse this.
    ticks: &'static [u8],
}
pub const SESSION: Kind = Kind {
    whole: b"knotrail.compute.evidence.1",
    withdrawn: b"knotrail.compute.evidence.2",
    ticks: b"knotrail.compute.evidence.3",
};
pub const EVOLUTION: Kind = Kind {
    whole: b"knotrail.compute.evolution.1",
    withdrawn: b"knotrail.compute.evolution.2",
    ticks: b"knotrail.compute.evolution.3",
};
/// What is stored under a name.
#[derive(Clone, Copy)]
pub enum Layout {
    Whole,
    Withdrawn,
    Ticks,
}
impl Kind {
    pub fn head(&self, name: &str, bytes: &[u8]) -> Pin {
        digest(self.ticks, [name.as_bytes(), bytes])
    }
    /// None if the digest fits no layout of this kind.
    pub fn layout(&self, name: &str, bytes: &[u8], id: Pin) -> Option<Layout> {
        let layouts = [
            (self.whole, Layout::Whole),
            (self.withdrawn, Layout::Withdrawn),
            (self.ticks, Layout::Ticks),
        ];
        let is_of = |domain: &[u8]| digest(domain, [name.as_bytes(), bytes]) == id;
        let found = layouts.into_iter().find(|(domain, _)| is_of(domain));
        found.map(|(_, layout)| layout)
    }
}
pub fn digest<const N: usize>(domain: &[u8], fields: [&[u8]; N]) -> Pin {
    let mut h = Sha256::new_with_prefix(domain);
    for field in fields {
        h.update((field.len() as u64).to_le_bytes());
        h.update(field);
    }
    h.finalize().into()
}
/// The digest of all ticks up to one, from that of the ticks before it.
pub fn chain(before: &Pin, tick: &[u8]) -> Pin {
    digest(TICK, [before, tick])
}

/// What is known without the ticks.
pub struct Head<V> {
    pub revision: Pin,
    pub ticks: u64,
    pub chain: Pin,
    /// Everything but observations.
    pub evidence: Evidence<V>,
}
fn put_observations<C: Codec>(w: &mut Writer, codec: &C, tick: &ByOccurrence<C::Value>) {
    w.u64(tick.len() as u64);
    for (id, value) in tick {
        w.u64(*id);
        w.blob(&codec.encode(value));
    }
}
pub fn tick<C: Codec>(codec: &C, observations: &ByOccurrence<C::Value>) -> Vec<u8> {
    let mut w = Writer::new();
    put_observations(&mut w, codec, observations);
    w.finish()
}
pub fn head<C: Codec>(
    codec: &C,
    revision: Pin,
    chain: Pin,
    evidence: &Evidence<C::Value>,
) -> Vec<u8> {
    let mut w = Writer::new();
    w.raw(&revision);
    w.u64(evidence.ticks());
    w.raw(&chain);
    w.u64(evidence.replacements.len() as u64);
    for ((tick, id), value) in &evidence.replacements {
        w.u64(*tick);
        w.u64(*id);
        w.blob(&codec.encode(value));
    }
    w.u64(evidence.withdrawn.len() as u64);
    for (tick, id) in &evidence.withdrawn {
        w.u64(*tick);
        w.u64(*id);
    }
    w.finish()
}

/// Reads what the functions above wrote.
struct Decoder<'a, C> {
    codec: &'a C,
    r: Reader<'a>,
}
impl<C: Codec> Decoder<'_, C> {
    fn value(&mut self) -> Result<Arc<C::Value>, Error> {
        let value = self.codec.decode(self.r.blob()?);
        value.map(Arc::new).ok_or(Error::Unsupported)
    }
    fn observations(&mut self) -> Result<ByOccurrence<C::Value>, Error> {
        let mut tick = ByOccurrence::new();
        for _ in 0..self.r.u64()? {
            tick.insert(self.r.u64()?, self.value()?);
        }
        Ok(tick)
    }
    fn replacements(&mut self, evidence: &mut Evidence<C::Value>) -> Result<(), Error> {
        for _ in 0..self.r.u64()? {
            let place = (self.r.u64()?, self.r.u64()?);
            evidence.replacements.insert(place, self.value()?);
        }
        Ok(())
    }
    fn withdrawn(&mut self, evidence: &mut Evidence<C::Value>) -> Result<(), Error> {
        for _ in 0..self.r.u64()? {
            evidence.withdrawn.insert((self.r.u64()?, self.r.u64()?));
        }
        Ok(())
    }
}
fn decoder<'a, C: Codec>(codec: &'a C, bytes: &'a [u8]) -> Decoder<'a, C> {
    let r = Reader::new(bytes);
    Decoder { codec, r }
}
pub fn read_tick<C: Codec>(codec: &C, bytes: &[u8]) -> Result<ByOccurrence<C::Value>, Error> {
    let mut d = decoder(codec, bytes);
    let tick = d.observations()?;
    d.r.finish()?;
    Ok(tick)
}
pub fn read_head<C: Codec>(codec: &C, bytes: &[u8]) -> Result<Head<C::Value>, Error> {
    let mut d = decoder(codec, bytes);
    let (revision, ticks, chain) = (d.r.pin()?, d.r.u64()?, d.r.pin()?);
    let mut evidence = Evidence::default();
    d.replacements(&mut evidence)?;
    d.withdrawn(&mut evidence)?;
    d.r.finish()?;
    Ok(Head {
        revision,
        ticks,
        chain,
        evidence,
    })
}
/// Evidence as versions up to 0.4 saved it, with the first commit.
pub fn read_whole<C: Codec>(
    codec: &C,
    bytes: &[u8],
    has_withdrawn: bool,
) -> Result<(Pin, Evidence<C::Value>), Error> {
    let mut d = decoder(codec, bytes);
    let (revision, ticks) = (d.r.pin()?, d.r.u64()?);
    let mut evidence = Evidence::default();
    for _ in 0..ticks {
        evidence.observations.push(d.observations()?);
    }
    d.replacements(&mut evidence)?;
    if has_withdrawn {
        d.withdrawn(&mut evidence)?;
    }
    d.r.finish()?;
    Ok((revision, evidence))
}
