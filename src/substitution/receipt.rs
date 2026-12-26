//! What is kept of a trial.
use super::Verdict;
use crate::{
    ordered2::{
        commit, edit,
        wire::{Reader, Writer},
        Commit, Edit, Store,
    },
    snapshot::{pin, Error, Id, Pin},
};
use std::collections::BTreeSet;

/// Leads receipts from before a verdict could be insufficient. They have no
/// digest at the end. Still read, no longer written.
const FIRST: &[u8] = b"knotrail.substitution.receipt.1";
/// Leads the bytes of a receipt.
const MAGIC: &[u8] = b"knotrail.substitution.receipt.2";
/// Verdicts as they are stored.
mod code {
    pub const REJECTED: u8 = 0;
    pub const ACCEPTED: u8 = 1;
    /// The reason follows. Not in the first format.
    pub const INSUFFICIENT: u8 = 2;
}

/// A trial and its verdict. It is enough to build the candidate again, also
/// one that was never published.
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
    /// What the contract concluded.
    pub verdict: Verdict,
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
        match &self.verdict {
            Verdict::Rejected => w.byte(code::REJECTED),
            Verdict::Accepted => w.byte(code::ACCEPTED),
            Verdict::Insufficient(missing) => {
                w.byte(code::INSUFFICIENT);
                w.blob(missing.as_bytes());
            }
        }
        let mut bytes = w.finish();
        bytes.extend(pin(&bytes));
        Ok(bytes)
    }
    /// Read what [`Receipt::encode`] wrote, in this version or an earlier one.
    /// A digest at the end shows damage. The first format had none, so there
    /// only damage to the structure shows, unless a repository kept the bytes.
    pub fn decode(bytes: &[u8]) -> Result<Self, Error> {
        let mut r = Reader::new(bytes);
        let is_first = match r.blob()? {
            FIRST => true,
            MAGIC => false,
            _ => return Err(Error::Unsupported),
        };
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
            verdict: match r.byte()? {
                code::REJECTED => Verdict::Rejected,
                code::ACCEPTED => Verdict::Accepted,
                code::INSUFFICIENT if !is_first => {
                    let missing = String::from_utf8(r.blob()?.to_vec());
                    Verdict::Insufficient(missing.map_err(|_| Error::Invalid)?)
                }
                _ => return Err(Error::Invalid),
            },
        };
        if !is_first {
            let content = &bytes[..bytes.len() - r.rest().len()];
            if r.pin()? != pin(content) {
                return Err(Error::Invalid);
            }
        }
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
