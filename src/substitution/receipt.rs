//! What is kept of a trial.
use crate::{
    ordered2::{
        commit, edit,
        wire::{Reader, Writer},
        Commit, Edit, Store,
    },
    snapshot::{Error, Id, Pin},
};
use std::collections::BTreeSet;

/// Leads the bytes of a receipt.
const MAGIC: &[u8] = b"knotrail.substitution.receipt.1";

/// A trial and its verdict. It is enough to build the candidate again, also
/// one that was rejected and never published.
#[derive(Clone, Debug, PartialEq)]
pub struct Receipt {
    /// Commit that the proposal started from.
    pub original: Pin,
    /// Commit that the edits lead to.
    pub candidate: Pin,
    /// What the proposal was allowed to replace.
    pub region: BTreeSet<Id>,
    /// What was proposed.
    pub edits: Vec<Edit>,
    /// See [`super::Contract::version`].
    pub contract: Pin,
    /// Encoded evidence about the original.
    pub before: Vec<u8>,
    /// Encoded evidence about the candidate.
    pub after: Vec<u8>,
    /// The verdict of the contract.
    pub is_accepted: bool,
}
impl Receipt {
    /// Bytes to store. [`Receipt::decode`] reads them.
    pub fn encode(&self) -> Result<Vec<u8>, Error> {
        let mut w = Writer::new();
        w.blob(MAGIC);
        w.raw(&self.original);
        w.raw(&self.candidate);
        w.u64(self.region.len() as u64);
        self.region.iter().for_each(|id| w.u64(*id));
        w.blob(&edit::encode(&self.edits)?);
        w.raw(&self.contract);
        w.blob(&self.before);
        w.blob(&self.after);
        w.byte(self.is_accepted.into());
        Ok(w.finish())
    }
    /// Read what [`Receipt::encode`] wrote.
    pub fn decode(bytes: &[u8]) -> Result<Self, Error> {
        let mut r = Reader::new(bytes);
        if r.blob()? != MAGIC {
            return Err(Error::Unsupported);
        }
        let (original, candidate, ids) = (r.pin()?, r.pin()?, r.u64()?);
        let ids: Vec<Id> = (0..ids).map(|_| r.u64()).collect::<Result<_, _>>()?;
        if !ids.is_sorted_by(|a, b| a < b) {
            return Err(Error::Invalid);
        }
        let receipt = Self {
            original,
            candidate,
            region: ids.into_iter().collect(),
            edits: edit::decode(r.blob()?)?,
            contract: r.pin()?,
            before: r.blob()?.to_vec(),
            after: r.blob()?.to_vec(),
            is_accepted: match r.byte()? {
                0 => false,
                1 => true,
                _ => return Err(Error::Invalid),
            },
        };
        r.finish()?;
        Ok(receipt)
    }
    /// Prepare the candidate again. It has the same identity as before.
    pub fn rebuild(&self, store: &Store<'_>) -> Result<Commit, Error> {
        let commit = commit(store, &[self.original], &self.edits)?;
        (commit.pin() == self.candidate)
            .then_some(commit)
            .ok_or(Error::Invalid)
    }
}
