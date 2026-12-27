//! Showing two versions of a region to a contract.
use super::{
    boundary::Part,
    fit::{fit, unused, Misfit},
    Contract, Displaced, Effort, Receipt, Verdict, Version,
};
use crate::{
    compute::CAUSE_VERSION,
    ordered2::{commit, Commit, Edit, Failure, Graph, Store},
    Error, Id, Pin,
};
use std::{collections::BTreeSet, error, fmt};

/// A replacement to try.
#[derive(Clone, Copy, Debug)]
pub struct Proposal<'a> {
    /// Commit to start from.
    pub original: Pin,
    /// Occurrences that may change or go. Everything the edits add joins them.
    pub region: &'a BTreeSet<Id>,
    /// Edits that build the replacement. They may point uses that read the
    /// region at another occurrence or port of it.
    pub edits: &'a [Edit],
}
/// Why a trial has no verdict. Nothing was published.
#[derive(Debug)]
#[non_exhaustive]
pub enum Refusal<E> {
    /// The proposal does not replace its region and nothing else.
    Misfit(Misfit),
    /// The recorded replacement is not in this commit as it was made, so there
    /// is nothing to compare. Only [`super::requalify_at`] says so.
    Displaced(Displaced),
    /// The receipt is about a candidate that runs from one tick on, and the
    /// contract about one that runs from another. Neither says anything about
    /// the other, so nothing was run.
    OtherStart {
        /// The first tick of the candidate in the receipt.
        receipt: u64,
        /// The first tick of the candidate under the contract.
        contract: u64,
    },
    /// The contract could not observe one of the versions.
    Contract(E),
    /// Reading, building or publishing failed.
    Failed(Failure),
}
impl<E: fmt::Display> fmt::Display for Refusal<E> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Misfit(e) => write!(f, "the proposal does not replace just its region: {e}"),
            Self::Displaced(e) => write!(f, "it cannot be compared in this commit: {e}"),
            Self::OtherStart { receipt, contract } => write!(
                f,
                "the receipt judges a replacement from tick {receipt} on, the contract one from tick {contract} on"
            ),
            Self::Contract(error) => write!(f, "the contract could not observe it: {error}"),
            Self::Failed(e) => write!(f, "reading, building or publishing failed: {e}"),
        }
    }
}
/// The contract's reason is part of the message, since it need not be an error
/// type itself.
impl<E: fmt::Debug + fmt::Display> error::Error for Refusal<E> {
    fn source(&self) -> Option<&(dyn error::Error + 'static)> {
        match self {
            Self::Misfit(e) => e.source(),
            Self::Displaced(e) => e.source(),
            Self::Contract(_) | Self::OtherStart { .. } => None,
            Self::Failed(e) => e.source(),
        }
    }
}
impl<E> From<Error> for Refusal<E> {
    fn from(e: Error) -> Self {
        Self::Failed(e.into())
    }
}
impl<E> From<Failure> for Refusal<E> {
    fn from(e: Failure) -> Self {
        Self::Failed(e)
    }
}
/// One version of the region.
#[derive(Clone, Debug)]
pub struct Side<T> {
    /// Its occurrences and where they touch the rest.
    pub part: Part,
    /// What the contract saw.
    pub evidence: T,
    /// What looking took, as the contract counted it.
    pub effort: Effort,
}
/// Both versions and the verdict, whatever it is.
#[derive(Clone, Debug)]
pub struct Trial<T> {
    /// The version there was.
    pub original: Side<T>,
    /// The proposed version.
    pub candidate: Side<T>,
    /// Occurrences left in the candidate's region that nothing outside depends
    /// on. They can go in another edit, unless they matter by themselves.
    pub unused: BTreeSet<Id>,
    /// What to keep.
    pub receipt: Receipt,
}
impl<T> Trial<T> {
    /// What the contract concluded.
    pub fn verdict(&self) -> &Verdict {
        &self.receipt.verdict
    }
}
/// Try a replacement in memory. This adds the candidate to the store, whatever
/// the verdict, and publishes nothing.
pub fn trial<C: Contract>(
    store: &mut Store<'_>,
    proposal: Proposal<'_>,
    contract: &C,
) -> Result<Trial<C::Evidence>, Refusal<C::Error>> {
    let candidate = admit(store, commit(store, &[proposal.original], proposal.edits)?)?;
    let old = Graph::open(store, proposal.original)?;
    let new = Graph::open(store, candidate)?;
    let Looked {
        before,
        after,
        unused,
    } = look(&old, &new, proposal.region, contract)?;
    let receipt = Receipt {
        original: proposal.original,
        candidate,
        region: proposal.region.clone(),
        edits: proposal.edits.to_vec(),
        causes: CAUSE_VERSION,
        contract: contract.version(),
        span: Some(contract.span()),
        rules: contract.rules(),
        before: contract.encode(&before.evidence),
        after: contract.encode(&after.evidence),
        verdict: contract.judge(&before.evidence, &after.evidence),
    };
    Ok(Trial {
        original: before,
        candidate: after,
        unused,
        receipt,
    })
}
/// What a contract saw of two versions.
pub(super) struct Looked<T> {
    pub before: Side<T>,
    pub after: Side<T>,
    pub unused: BTreeSet<Id>,
}
/// Show both versions to a contract if they differ only inside the region.
pub(super) fn look<C: Contract>(
    old: &Graph<'_>,
    new: &Graph<'_>,
    region: &BTreeSet<Id>,
    contract: &C,
) -> Result<Looked<C::Evidence>, Refusal<C::Error>> {
    let placed = fit(old, new, region)?.map_err(Refusal::Misfit)?;
    let observe = |graph, part| {
        let mut version = Version {
            original: old,
            graph,
            part: &part,
            effort: Effort::default(),
        };
        let evidence = contract.observe(&mut version);
        let effort = version.effort;
        Ok::<_, Refusal<C::Error>>(Side {
            evidence: evidence.map_err(Refusal::Contract)?,
            effort,
            part,
        })
    };
    Ok(Looked {
        unused: unused(new, &placed.after)?,
        before: observe(old, placed.before)?,
        after: observe(new, placed.after)?,
    })
}
/// Evidence for one first tick is none for another.
pub(super) fn is_same_start<C: Contract>(
    receipt: &Receipt,
    contract: &C,
) -> Result<(), Refusal<C::Error>> {
    let (receipt, contract) = (receipt.from(), contract.span().from);
    match receipt == contract {
        true => Ok(()),
        false => Err(Refusal::OtherStart { receipt, contract }),
    }
}
/// The commit may be there already, from an earlier trial or publication.
pub(super) fn admit(store: &mut Store<'_>, commit: Commit) -> Result<Pin, Error> {
    let pin = commit.pin();
    match Graph::open(store, pin) {
        Ok(_) => Ok(pin),
        Err(_) => commit.admit(store),
    }
}
/// A recorded trial, looked at once more.
#[derive(Clone, Debug)]
pub struct Requalified<T> {
    /// The new trial.
    pub trial: Trial<T>,
    /// Whether the verdict, its reason and the evidence are those of the receipt,
    /// byte for byte. None if they cannot be compared: the contract is another
    /// one, or the evidence differs and was made under [other causes](Receipt::causes),
    /// which can be the reason.
    pub is_reproduced: Option<bool>,
}
/// Repeat a recorded trial with the same contract, or with a stricter one that
/// has learned something since. What was accepted can turn out rejected or lack
/// evidence, and the receipt stays as it was. The store must hold the original.
///
/// The contract must let the candidate run from the same tick as the receipt
/// does, or this is [`Refusal::OtherStart`].
///
/// This starts from the original commit again and knows nothing of later edits.
/// To ask about the graph as it is today, use [`super::requalify_at`].
pub fn requalify<C: Contract>(
    store: &mut Store<'_>,
    receipt: &Receipt,
    contract: &C,
) -> Result<Requalified<C::Evidence>, Refusal<C::Error>> {
    is_same_start(receipt, contract)?;
    let proposal = Proposal {
        original: receipt.original,
        region: &receipt.region,
        edits: &receipt.edits,
    };
    let trial = trial(store, proposal, contract)?;
    if trial.receipt.candidate != receipt.candidate {
        return Err(Error::Invalid.into());
    }
    let now = &trial.receipt;
    let is_same = (&now.before, &now.after) == (&receipt.before, &receipt.after);
    let is_comparable =
        now.contract == receipt.contract && (is_same || now.causes == receipt.causes);
    let is_reproduced = is_comparable.then(|| is_same && now.verdict == receipt.verdict);
    Ok(Requalified {
        trial,
        is_reproduced,
    })
}
