//! The stored commit object.
use super::{
    store::{Objects, Store},
    wire::{Kind, Reader, Writer},
};
use crate::{Error, Pin};
use std::collections::BTreeSet;

pub(crate) const MAX_PARENTS: usize = 16;

/// A commit continues each of its parents once.
pub(crate) fn has_repeats(parents: &[Pin]) -> bool {
    parents.iter().collect::<BTreeSet<_>>().len() != parents.len()
}
/// Ordered parents, the graph state and the changes that produced it.
pub(crate) struct Header {
    pub parents: Vec<Pin>,
    pub state: Pin,
    pub changes: Pin,
}
impl Header {
    pub fn encode(&self) -> Vec<u8> {
        let mut w = Writer::object(Kind::Commit);
        w.u64(self.parents.len() as u64);
        self.parents.iter().for_each(|p| w.raw(p));
        w.raw(&self.state);
        w.raw(&self.changes);
        w.finish()
    }
    /// One that another commit or a session names.
    pub fn load(store: &Store<'_>, commit: &Pin) -> Result<Self, Error> {
        Self::decode(store.get(commit)?)
    }
    /// One that the caller asks for by name.
    pub fn asked(store: &Store<'_>, commit: &Pin) -> Result<Self, Error> {
        Self::decode(store.find(commit)?.ok_or(Error::Missing)?)
    }
    pub fn decode(bytes: &[u8]) -> Result<Self, Error> {
        let mut r = Reader::object(bytes, Kind::Commit)?;
        let len = r.size()?;
        if len > MAX_PARENTS {
            return Err(Error::Limit);
        }
        let header = Self {
            parents: (0..len).map(|_| r.pin()).collect::<Result<_, _>>()?,
            state: r.pin()?,
            changes: r.pin()?,
        };
        r.finish()?;
        (!has_repeats(&header.parents))
            .then_some(header)
            .ok_or(Error::Invalid)
    }
}
