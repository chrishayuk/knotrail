//! Directed uses with an identity of their own.
use super::{
    record::{finite, Body, Record},
    tree::Key,
    wire::{Reader, Writer},
};
use crate::snapshot::{Error, Id};

/// A directed use to store. The ID names this use for as long as it exists,
/// including when its slot, target or properties change.
#[derive(Clone, Debug, PartialEq)]
pub struct EdgeDecl {
    /// Positive ID, unique in the graph and never reused by the publisher.
    pub id: Id,
    /// Destination occurrence.
    pub target: Id,
    /// Output port of the destination.
    pub port: u32,
    /// Finite binary64 multiplier.
    pub weight: f64,
    /// Role, origin and properties.
    pub body: Body,
}
impl EdgeDecl {
    pub(crate) fn encode(&self) -> Result<Vec<u8>, Error> {
        if self.id == 0 {
            return Err(Error::Invalid);
        }
        let mut w = Writer::new();
        w.u64(self.id);
        w.u64(self.target);
        w.u64(finite(self.weight)?.to_bits());
        w.u32(self.port);
        w.raw(self.body.as_bytes());
        Ok(w.finish())
    }
    pub(crate) fn decode(bytes: &[u8]) -> Result<Self, Error> {
        // Position is not part of a declaration.
        Outgoing::decode(Key::default(), bytes).map(|u| u.declaration())
    }
}
/// One directed use in a pinned graph.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Outgoing<'a> {
    /// Stable identity of this use.
    pub id: Id,
    /// Consuming occurrence.
    pub owner: Id,
    /// Position in the owner's ordered row at this revision.
    pub slot: usize,
    /// Destination occurrence.
    pub target: Id,
    /// Output port of the destination.
    pub port: u32,
    /// Finite multiplier.
    pub weight: f64,
    /// Role, origin and typed properties.
    pub record: Record<'a>,
}
impl<'a> Outgoing<'a> {
    pub(crate) fn decode([owner, slot, _]: Key, bytes: &'a [u8]) -> Result<Self, Error> {
        let mut r = Reader::new(bytes);
        let id = r.u64()?;
        if id == 0 {
            return Err(Error::Invalid);
        }
        Ok(Self {
            id,
            owner,
            slot: slot.try_into().map_err(|_| Error::Limit)?,
            target: r.u64()?,
            weight: finite(f64::from_bits(r.u64()?))?,
            port: r.u32()?,
            record: Record::decode(r.rest())?,
        })
    }
    /// Copy into an editable declaration.
    pub fn declaration(&self) -> EdgeDecl {
        EdgeDecl {
            id: self.id,
            target: self.target,
            port: self.port,
            weight: self.weight,
            body: self.record.into(),
        }
    }
}
/// A reverse reference. Resolve the slot through the owner's row.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Incoming {
    /// Consuming occurrence.
    pub owner: Id,
    /// Stable identity of the use.
    pub edge: Id,
}
