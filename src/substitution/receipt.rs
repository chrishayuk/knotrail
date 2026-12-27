//! What is kept of a trial.
use super::{stored, Verdict};
use crate::{
    ordered2::{
        commit, edit,
        wire::{Reader, Writer},
        Commit, Edit, Store,
    },
    Error, Id, Pin,
};
use std::collections::BTreeSet;

/// Leads receipts from before a verdict could be insufficient. They have no
/// digest at the end. Still read, no longer written.
const FIRST: &[u8] = b"knotrail.substitution.receipt.1";
/// Leads the bytes of a receipt.
const MAGIC: &[u8] = b"knotrail.substitution.receipt.2";
/// Leads receipts of a replacement that was accepted within a tolerance, so
/// that a version that knows no tolerance refuses them.
const TOLERANT: &[u8] = b"knotrail.substitution.receipt.3";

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
        w.blob(match self.verdict {
            Verdict::Within { .. } => TOLERANT,
            _ => MAGIC,
        });
        w.raw(&self.original);
        w.raw(&self.candidate);
        w.u64(self.region.len() as u64);
        self.region.iter().for_each(|id| w.u64(*id));
        w.blob(&edit::encode(&self.edits)?);
        w.raw(&self.contract);
        w.blob(&self.before);
        w.blob(&self.after);
        stored::write(&mut w, &self.verdict)?;
        Ok(stored::seal(w))
    }
    /// Read what [`Receipt::encode`] wrote, in this version or an earlier one.
    /// A digest at the end shows damage. The first format had none, so there
    /// only damage to the structure shows, unless a repository kept the bytes.
    pub fn decode(bytes: &[u8]) -> Result<Self, Error> {
        let mut r = Reader::new(bytes);
        let format = r.blob()?;
        if ![FIRST, MAGIC, TOLERANT].contains(&format) {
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
            verdict: stored::read(&mut r)?,
        };
        // Each format holds the verdicts that it was made for and no other.
        let is_known = match receipt.verdict {
            Verdict::Accepted | Verdict::Rejected => format != TOLERANT,
            Verdict::Insufficient(_) => format == MAGIC,
            Verdict::Within { .. } => format == TOLERANT,
        };
        if !is_known {
            return Err(Error::Invalid);
        }
        match format == FIRST {
            true => r.finish()?,
            false => stored::unseal(bytes, r)?,
        }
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
