//! Trials against a repository.
use super::{trial, Check, Contract, Proposal, Receipt, Refusal, Trial, Verdict};
use crate::{
    ordered2::{commit, Failure, Note, Repository, Verify},
    Error, Pin,
};

/// Names receipts among the notes of a repository.
const KIND: &str = "substitution";
/// Names checks. They are apart, so that a version that does not know them can
/// still list receipts.
const CHECK: &str = "substitution.check";

/// Try a replacement of what a branch holds and publish it if the contract
/// accepts it, be it within a tolerance, or prefers it. The commit and its receipt are published
/// together or not at all.
///
/// Any other verdict writes nothing. Neither does a refusal, or a branch that
/// has moved, before or during the trial. No lock is held while the contract
/// observes. After a database error, check where the head is.
pub fn substitute<C: Contract>(
    repository: &mut Repository,
    branch: &str,
    proposal: Proposal<'_>,
    contract: &C,
) -> Result<Trial<C::Evidence>, Refusal<C::Error>> {
    if repository.head(branch)? != Some(proposal.original) {
        return Err(Error::Stale.into());
    }
    let mut store = repository.load(Verify::OnRead)?;
    // Prepared before the trial adds anything, so that it holds all that is new.
    let commit = commit(&store, &[proposal.original], proposal.edits)?;
    let done = trial(&mut store, proposal, contract)?;
    let is_wanted = match done.verdict() {
        Verdict::Accepted | Verdict::Within { .. } | Verdict::Preferred { .. } => true,
        Verdict::Rejected | Verdict::Insufficient(_) => false,
    };
    if is_wanted {
        let note = done.receipt.note()?;
        repository.publish(branch, &commit, &[note])?;
    }
    Ok(done)
}
/// Receipts about a commit, whether it was the original or the candidate, in
/// the order they were kept.
pub fn receipts(repository: &Repository, commit: Pin) -> Result<Vec<Receipt>, Failure> {
    let notes = repository.notes(KIND)?;
    let mut found = vec![];
    for note in notes {
        let receipt = Receipt::decode(&note)?;
        if [receipt.original, receipt.candidate].contains(&commit) {
            found.push(receipt);
        }
    }
    Ok(found)
}
impl Receipt {
    fn note(&self) -> Result<Note, Error> {
        Ok(Note {
            kind: KIND.into(),
            data: self.encode()?,
        })
    }
    /// Keep this receipt without publishing anything, for example that of a
    /// rejected trial, so that nobody has to repeat it, or of one to ask again
    /// when there is more evidence.
    pub fn keep(&self, repository: &mut Repository) -> Result<(), Failure> {
        repository.add_notes(&[self.note()?])
    }
}
/// Checks of a receipt in later commits, in the order they were kept.
pub fn checks(repository: &Repository, receipt: &Receipt) -> Result<Vec<Check>, Failure> {
    let receipt = receipt.identity()?;
    let mut found = vec![];
    for note in repository.notes(CHECK)? {
        let check = Check::decode(&note)?;
        if check.receipt == receipt {
            found.push(check);
        }
    }
    Ok(found)
}
impl Check {
    /// Keep this check, whatever its verdict. A replacement that no longer
    /// holds stays in the graph until you [take it back](crate::ordered2::revert).
    pub fn keep(&self, repository: &mut Repository) -> Result<(), Failure> {
        repository.add_notes(&[Note {
            kind: CHECK.into(),
            data: self.encode()?,
        }])
    }
}
