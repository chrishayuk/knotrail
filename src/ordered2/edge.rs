//! Directed uses with an identity of their own.
use super::{
    record::{finite, Body, Record},
    tree::Key,
    wire::Reader,
};
use crate::{Error, Id};

/// Bytes of a use before its body.
const HEAD: usize = 28;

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
        let head = head(self.id, self.target, finite(self.weight)?, self.port);
        Ok([&head, self.body.as_bytes()].concat())
    }
    pub(crate) fn decode(bytes: &[u8]) -> Result<Self, Error> {
        // Position is not part of a declaration.
        Outgoing::decode(Key::default(), bytes).map(|u| u.declaration())
    }
}
/// The bytes of a use before its body. Causes hash them too.
fn head(id: Id, target: Id, weight: f64, port: u32) -> [u8; HEAD] {
    let mut out = [0; HEAD];
    out[..8].copy_from_slice(&id.to_le_bytes());
    out[8..16].copy_from_slice(&target.to_le_bytes());
    out[16..24].copy_from_slice(&weight.to_bits().to_le_bytes());
    out[24..].copy_from_slice(&port.to_le_bytes());
    out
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
    /// Its stored bytes are these and then its record. Reading it has checked
    /// what [`EdgeDecl::encode`] checks.
    #[cfg(feature = "compute")]
    pub(crate) fn head(&self) -> [u8; HEAD] {
        head(self.id, self.target, self.weight, self.port)
    }
    /// Whether it is stored in the same bytes as this declaration would be.
    pub(crate) fn is(&self, edge: &EdgeDecl) -> bool {
        head(self.id, self.target, self.weight, self.port)
            == head(edge.id, edge.target, edge.weight, edge.port)
            && self.record == edge.body.record()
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
