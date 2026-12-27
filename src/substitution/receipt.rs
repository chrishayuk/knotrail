//! What is kept of a trial.
use super::{stored, Rules, Span, Verdict};
use crate::{
    compute::CAUSE_VERSION,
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
/// Leads receipts of v0.7 and v0.8. Written only for a receipt that was read in
/// this format, so that it keeps its identity.
const SECOND: &[u8] = b"knotrail.substitution.receipt.2";
/// The same for one of a replacement that was accepted within a tolerance.
const TOLERANT: &[u8] = b"knotrail.substitution.receipt.3";
/// Leads the bytes of a receipt whose evidence was made under
/// [`CAUSE_VERSION`], whatever its verdict.
const MAGIC: &[u8] = b"knotrail.substitution.receipt.4";
/// The version of the causes before they had one.
const UNNAMED: u64 = 1;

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
    /// The rules of the causes that the evidence was made under, which is
    /// [`CAUSE_VERSION`] for a new receipt and 1 for one from before v0.9.
    ///
    /// The engine puts no cause into a receipt. But a value can hold one, if an
    /// operation reads [the history](crate::compute::Input::history), and so can
    /// the evidence of your own contract.
    pub causes: u64,
    /// From which tick the candidate ran, and which ticks were judged, as
    /// [the contract said](super::Contract::span). The engine keeps this and
    /// does not check that it ran that way. For a contract of your own it is
    /// your word. Only a span that cannot be is refused: ticks that run
    /// backwards, or a first tick after the last judged one. None for
    /// a receipt from before v0.9, which counts as from the start: [`Panel`]
    /// knew nothing else.
    ///
    /// [`Panel`]: super::Panel
    pub span: Option<Span>,
    /// What the versions ran with, as [the contract said](super::Contract::rules).
    /// None if it said nothing, and for a receipt from before v0.9.
    pub rules: Option<Rules>,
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
        if self.span.is_none() && self.rules.is_some() {
            // The older formats have no place for them.
            return Err(Error::Invalid);
        }
        let mut w = Writer::new();
        w.blob(match (self.causes, &self.span, &self.verdict) {
            (CAUSE_VERSION, Some(_), _) => MAGIC,
            // There was no preference then, and no span.
            (UNNAMED, None, Verdict::Within { .. }) => TOLERANT,
            (UNNAMED, None, Verdict::Preferred { .. }) => return Err(Error::Invalid),
            (UNNAMED, None, _) => SECOND,
            (CAUSE_VERSION | UNNAMED, ..) => return Err(Error::Invalid),
            _ => return Err(Error::Unsupported),
        });
        w.raw(&self.original);
        w.raw(&self.candidate);
        w.u64(self.region.len() as u64);
        self.region.iter().for_each(|id| w.u64(*id));
        w.blob(&edit::encode(&self.edits)?);
        w.raw(&self.contract);
        if let Some(span) = &self.span {
            stored::write_span(&mut w, span)?;
            stored::write_rules(&mut w, self.rules.as_ref());
        }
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
        if ![FIRST, SECOND, TOLERANT, MAGIC].contains(&format) {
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
            causes: match format == MAGIC {
                true => CAUSE_VERSION,
                false => UNNAMED,
            },
            contract: r.pin()?,
            span: match format == MAGIC {
                true => Some(stored::read_span(&mut r)?),
                false => None,
            },
            rules: match format == MAGIC {
                true => stored::read_rules(&mut r)?,
                false => None,
            },
            before: r.blob()?.to_vec(),
            after: r.blob()?.to_vec(),
            verdict: stored::read(&mut r)?,
        };
        // Each older format holds the verdicts that it was made for and no other.
        let is_known = match receipt.verdict {
            Verdict::Accepted | Verdict::Rejected => format != TOLERANT,
            Verdict::Insufficient(_) => format == SECOND,
            Verdict::Within { .. } => format == TOLERANT,
            Verdict::Preferred { .. } => false,
        };
        if !is_known && format != MAGIC {
            return Err(Error::Invalid);
        }
        match format == FIRST {
            true => r.finish()?,
            false => stored::unseal(bytes, r)?,
        }
        Ok(receipt)
    }
    /// The first tick that ran on the candidate.
    pub(super) fn from(&self) -> u64 {
        self.span.as_ref().map_or(0, |span| span.from)
    }
    /// Prepare the candidate again. It has the same identity as before.
    pub fn rebuild(&self, store: &Store<'_>) -> Result<Commit, Error> {
        let commit = commit(store, &[self.original], &self.edits)?;
        (commit.pin() == self.candidate)
            .then_some(commit)
            .ok_or(Error::Invalid)
    }
}
