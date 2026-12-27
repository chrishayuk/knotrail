//! A whole `ordered1` history, one revision after the other.
use super::{
    commit::{commit, Commit},
    convert::{declare, declare_use, import},
    edge::{EdgeDecl, Outgoing},
    edit::Edit,
    store::Store,
    view::Graph,
};
use crate::{
    snapshot::{Edge, Snapshot},
    Error, Id, Pin,
};

/// Turns the revisions of an `ordered1` journal into commits, oldest first.
///
/// The first one is [imported](import) whole. Each later one becomes a commit
/// with only what it changed. [`super::export`] gives back the same bytes for
/// every revision, so nothing is lost and the way back stays open.
///
/// `ordered1` has no edge IDs, so this decides which use is still the same one.
/// In a row that changed, the uses before the first difference and after the
/// last one keep their IDs. Those in between keep theirs too if there are as
/// many as before, as if edited in place. Otherwise they get new IDs, which are
/// never used again.
#[derive(Clone, Debug, Default)]
pub struct Migration {
    /// Root and commit of the last revision.
    last: Option<(Pin, Pin)>,
    /// Highest edge ID given out.
    edge: Id,
}
impl Migration {
    /// Start with any revision. What came before it is not carried over.
    pub fn new() -> Self {
        Self::default()
    }
    /// Prepare the commit for the next revision. Admit it to the store before
    /// the one after. A revision whose parent is not the last one is refused,
    /// and nothing changes then.
    pub fn next(&mut self, store: &Store<'_>, source: Snapshot<'_>) -> Result<Commit, Error> {
        let (made, edge) = match self.last {
            None => {
                let (_, uses) = source.counts();
                (import(store, source)?, uses as Id)
            }
            Some((root, _)) if source.parent() != root => return Err(Error::Stale),
            Some((_, parent)) => {
                let (edits, edge) = changes(&Graph::open(store, parent)?, source, self.edge)?;
                (commit(store, &[parent], &edits)?, edge)
            }
        };
        self.last = Some((source.root(), made.pin()));
        self.edge = edge;
        Ok(made)
    }
}
/// What turns a graph into a snapshot, and the highest edge ID after it.
fn changes(
    before: &Graph<'_>,
    source: Snapshot<'_>,
    mut last: Id,
) -> Result<(Vec<Edit>, Id), Error> {
    let mut edits = vec![];
    let mut old = before.nodes()?.into_iter().peekable();
    let gone = |id| [Edit::SetRow(id, vec![]), Edit::RemoveNode(id)];
    for node in source.nodes() {
        while let Some(removed) = old.next_if(|old| old.id < node.id) {
            edits.extend(gone(removed.id));
        }
        let body = declare(&node)?;
        let same = old.next_if(|old| old.id == node.id);
        if same.is_none_or(|old| old.record != body.record()) {
            edits.push(Edit::PutNode(node.id, body));
        }
        let uses: Vec<_> = source.row(node.id)?.uses().map(|u| u.edge).collect();
        if let Some(row) = follow(&before.uses(node.id)?, &uses, &mut last)? {
            edits.push(Edit::SetRow(node.id, row));
        }
    }
    edits.extend(old.flat_map(|old| gone(old.id)));
    Ok((edits, last))
}
/// The new row with the IDs that it keeps, or None if it did not change.
fn follow(
    old: &[Outgoing<'_>],
    new: &[Edge<'_>],
    last: &mut Id,
) -> Result<Option<Vec<EdgeDecl>>, Error> {
    let is_same = |(old, new): (&Outgoing<'_>, &Edge<'_>)| {
        (old.target, old.port, old.weight.to_bits()) == (new.target, new.port, new.weight.to_bits())
            && (old.record.label, old.record.origin) == (new.role, new.origin)
    };
    let shorter = old.len().min(new.len());
    let head = old
        .iter()
        .zip(new)
        .take_while(|pair| is_same(*pair))
        .count();
    if head == old.len() && head == new.len() {
        return Ok(None);
    }
    let backwards = old.iter().rev().zip(new.iter().rev());
    let tail = backwards
        .take(shorter - head)
        .take_while(|pair| is_same(*pair))
        .count();
    let is_edited_in_place = old.len() == new.len();
    let mut id = |slot: usize| {
        if slot < head || is_edited_in_place {
            old[slot].id
        } else if slot >= new.len() - tail {
            old[slot + old.len() - new.len()].id
        } else {
            *last += 1;
            *last
        }
    };
    let row = (0..)
        .zip(new)
        .map(|(slot, edge)| declare_use(id(slot), edge));
    row.collect::<Result<_, _>>().map(Some)
}
