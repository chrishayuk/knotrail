//! Whether a published replacement still holds after later edits.
use super::{
    trial::{admit, is_same_start, look, Looked, Refusal, Side},
    Check, Contract, Receipt,
};
use crate::{
    ordered2::{diff, revert, Commit, Conflict, Graph, Merged, Store},
    Error, Id, Pin,
};
use std::{collections::BTreeSet, error, fmt};

/// Why a commit cannot be compared with itself without a replacement.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Displaced {
    /// The commit that made the replacement is not in this one's history.
    Never,
    /// It was taken back. Nothing that it changed is still as it left it.
    Gone,
    /// Later edits changed these parts of it, or need what taking it back would
    /// remove. A second replacement on top does so too.
    Changed(Vec<Conflict>),
    /// This use, added later, reads an occurrence that only the replacement
    /// has. Without the replacement there is nothing to compare it with.
    Read(Id),
}
impl fmt::Display for Displaced {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Never => f.write_str("the commit does not come after the replacement"),
            Self::Gone => f.write_str("the replacement was taken back before this commit"),
            Self::Changed(parts) => {
                f.write_str("later edits changed the replacement:")?;
                for (n, part) in parts.iter().enumerate() {
                    f.write_str(if n == 0 { " " } else { ", " })?;
                    match part {
                        Conflict::Node(id) => write!(f, "occurrence {id}")?,
                        Conflict::Row(id) => write!(f, "the row of {id}")?,
                        Conflict::Combined(e) => write!(f, "the graph without it is refused: {e}")?,
                    }
                }
                Ok(())
            }
            Self::Read(id) => write!(f, "use {id} reads what only the replacement has"),
        }
    }
}
impl error::Error for Displaced {}

/// A recorded replacement as it stands in a later commit.
#[derive(Clone, Debug)]
pub struct Standing<T> {
    /// The commit with the replacement taken back.
    pub without: Side<T>,
    /// The commit as it is.
    pub with: Side<T>,
    /// What to keep.
    pub check: Check,
}
/// Ask whether a published replacement still holds in a later commit, such as
/// the head of a branch.
///
/// The contract compares that commit with the same commit without the
/// replacement, so both have every other later edit. Uses that were added since
/// and read the region are part of its boundary. Nothing of the old evidence
/// counts, and the receipt stays as it was. Its own verdict is not asked.
///
/// The contract must let the replacement run from the same tick as the receipt
/// does, or this is [`Refusal::OtherStart`].
///
/// The replacement must still be there as it was made. Otherwise this is
/// [`Refusal::Displaced`], which says why. This adds the commit without the
/// replacement to the store and publishes nothing. The limit bounds how many
/// commits are searched, as for [`revert`].
pub fn requalify_at<C: Contract>(
    store: &mut Store<'_>,
    receipt: &Receipt,
    commit: Pin,
    limit: usize,
    contract: &C,
) -> Result<Standing<C::Evidence>, Refusal<C::Error>> {
    is_same_start(receipt, contract)?;
    let without = without(store, receipt, commit, limit)?.map_err(Refusal::Displaced)?;
    let without = admit(store, without)?;
    let old = Graph::open(store, without)?;
    let new = Graph::open(store, commit)?;
    // Later edits can have removed a part that the replacement left alone.
    let mut region = BTreeSet::new();
    for id in &receipt.region {
        if old.contains(*id)? {
            region.insert(*id);
        }
    }
    let Looked { before, after, .. } = look(&old, &new, &region, contract)?;
    let check = Check {
        receipt: receipt.identity()?,
        commit,
        without,
        contract: contract.version(),
        span: Some(contract.span()),
        before: contract.encode(&before.evidence),
        after: contract.encode(&after.evidence),
        verdict: contract.judge(&before.evidence, &after.evidence),
    };
    Ok(Standing {
        without: before,
        with: after,
        check,
    })
}
/// The commit with the replacement taken back, if all of it is still there.
fn without(
    store: &Store<'_>,
    receipt: &Receipt,
    commit: Pin,
    limit: usize,
) -> Result<Result<Commit, Displaced>, Error> {
    let now = Graph::open(store, commit)?;
    // So that what is taken back is what the receipt describes.
    receipt.rebuild(store)?;
    let undone = match revert(store, commit, receipt.candidate, limit) {
        Err(Error::Missing) => return Ok(Err(Displaced::Never)),
        undone => undone?,
    };
    let original = Graph::open(store, receipt.original)?;
    let candidate = Graph::open(store, receipt.candidate)?;
    // Revert skips a part that is back already. Half a replacement is another
    // one, which nobody has tried, so every part has to be there.
    let made = Touched::between(&original, &candidate)?;
    let changed = made.shared(&Touched::between(&candidate, &now)?);
    if !changed.is_empty() {
        let left = made.shared(&Touched::between(&original, &now)?);
        return Ok(Err(match left.is_empty() {
            true => Displaced::Gone,
            false => Displaced::Changed(changed),
        }));
    }
    Ok(match undone {
        Merged::Clean(commit) => Ok(commit),
        Merged::Conflicts(conflicts) => Err(match reader(&original, &candidate, &now, &made)? {
            Some(id) => Displaced::Read(id),
            None => Displaced::Changed(conflicts),
        }),
    })
}
/// A use added later that reads an occurrence which only the replacement has.
fn reader(
    original: &Graph<'_>,
    candidate: &Graph<'_>,
    now: &Graph<'_>,
    made: &Touched,
) -> Result<Option<Id>, Error> {
    for &id in &made.nodes {
        if original.contains(id)? {
            continue;
        }
        let known = candidate.incoming(id)?;
        let is_known = |edge| known.iter().any(|reader| reader.edge == edge);
        let later = now.incoming(id)?.into_iter().find(|r| !is_known(r.edge));
        if let Some(reader) = later {
            return Ok(Some(reader.edge));
        }
    }
    Ok(None)
}
/// Changed declarations, and owners of changed rows. A row counts as one part,
/// as in a merge, because the order of its uses matters.
struct Touched {
    nodes: BTreeSet<Id>,
    rows: BTreeSet<Id>,
}
impl Touched {
    fn between(a: &Graph<'_>, b: &Graph<'_>) -> Result<Self, Error> {
        let changes = diff(a, b)?;
        let sides = changes.edges.iter().flat_map(|c| [&c.before, &c.after]);
        Ok(Self {
            nodes: changes.nodes.iter().map(|c| c.id).collect(),
            rows: sides.flatten().map(|e| e.owner).collect(),
        })
    }
    fn shared(&self, other: &Self) -> Vec<Conflict> {
        let nodes = self.nodes.intersection(&other.nodes);
        let rows = self.rows.intersection(&other.rows);
        let nodes = nodes.map(|id| Conflict::Node(*id));
        nodes.chain(rows.map(|id| Conflict::Row(*id))).collect()
    }
}
