//! Showing two versions of a region to a contract.
use super::{
    boundary::Part,
    fit::{fit, unused, Misfit},
    Contract, Receipt, Verdict,
};
use crate::{
    ordered2::{commit, Edit, Failure, Graph, Store},
    snapshot::{Error, Id, Pin},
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
pub enum Refusal<E> {
    /// The proposal does not replace its region and nothing else.
    Misfit(Misfit),
    /// The contract could not observe one of the versions.
    Contract(E),
    /// Reading, building or publishing failed.
    Failed(Failure),
}
impl<E: fmt::Display> fmt::Display for Refusal<E> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Misfit(_) => f.write_str("the proposal does not replace just its region"),
            Self::Contract(error) => write!(f, "the contract could not observe it: {error}"),
            Self::Failed(_) => f.write_str("reading, building or publishing failed"),
        }
    }
}
/// The contract's reason is part of the message, since it need not be an error
/// type itself.
impl<E: fmt::Debug + fmt::Display> error::Error for Refusal<E> {
    fn source(&self) -> Option<&(dyn error::Error + 'static)> {
        match self {
            Self::Misfit(e) => Some(e),
            Self::Contract(_) => None,
            Self::Failed(e) => Some(e),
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
    let placed = fit(&old, &new, proposal.region)?.map_err(Refusal::Misfit)?;
    let observe = |graph, part| {
        let evidence = contract.observe(graph, &part);
        Ok::<_, Refusal<C::Error>>(Side {
            evidence: evidence.map_err(Refusal::Contract)?,
            part,
        })
    };
    let unused = unused(&new, &placed.after)?;
    let before = observe(&old, placed.before)?;
    let after = observe(&new, placed.after)?;
    let receipt = Receipt {
        original: proposal.original,
        candidate,
        region: proposal.region.clone(),
        edits: proposal.edits.to_vec(),
        contract: contract.version(),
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
/// The commit may be there already, from an earlier trial or publication.
fn admit(store: &mut Store<'_>, commit: crate::ordered2::Commit) -> Result<Pin, Error> {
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
    /// byte for byte. None if the contract is another one, as its evidence cannot
    /// be compared.
    pub is_reproduced: Option<bool>,
}
/// Repeat a recorded trial with the same contract, or with a stricter one that
/// has learned something since. What was accepted can turn out rejected or lack
/// evidence, and the receipt stays as it was. The store must hold the original.
pub fn requalify<C: Contract>(
    store: &mut Store<'_>,
    receipt: &Receipt,
    contract: &C,
) -> Result<Requalified<C::Evidence>, Refusal<C::Error>> {
    let proposal = Proposal {
        original: receipt.original,
        region: &receipt.region,
        edits: &receipt.edits,
    };
    let trial = trial(store, proposal, contract)?;
    if trial.receipt.candidate != receipt.candidate {
        return Err(Error::Invalid.into());
    }
    let is_reproduced = (trial.receipt.contract == receipt.contract).then(|| {
        let now = &trial.receipt;
        let is_same_verdict = now.verdict == receipt.verdict;
        is_same_verdict && (&now.before, &now.after) == (&receipt.before, &receipt.after)
    });
    Ok(Requalified {
        trial,
        is_reproduced,
    })
}
