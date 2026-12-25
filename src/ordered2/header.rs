//! The stored commit object.
use super::{
    store::{Objects, Store},
    wire::{Kind, Reader, Writer},
};
use crate::snapshot::{Error, Pin};

pub(crate) const MAX_PARENTS: usize = 16;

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
    pub fn load(store: &Store<'_>, commit: &Pin) -> Result<Self, Error> {
        let mut r = Reader::object(store.get(commit)?, Kind::Commit)?;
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
        Ok(header)
    }
}
