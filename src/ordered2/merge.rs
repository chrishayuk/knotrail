//! Structural three-way merge.
use super::{
    commit::{commit, Commit},
    diff::changed,
    edge::{EdgeDecl, Outgoing},
    edit::Edit,
    history::{find_ancestor, merge_base},
    record::Record,
    schema::{node_key, Map},
    store::Store,
    view::Graph,
};
use crate::{Error, Id, Pin};
use std::collections::BTreeSet;

/// A place where both sides made different changes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Conflict {
    /// Different declarations of one occurrence.
    Node(Id),
    /// Different ordered rows for one owner.
    Row(Id),
    /// Each side is valid alone but the combined graph is refused.
    Combined(Error),
}
/// Outcome of a structural merge.
#[derive(Debug)]
pub enum Merged {
    /// A prepared commit with both parents.
    Clean(Commit),
    /// Nothing was prepared.
    Conflicts(Vec<Conflict>),
}
/// Combine two histories by occurrence and by complete ordered row.
///
/// Rows are the unit because the order of uses is significant. A clean result
/// is a structurally valid graph. It is not evidence that the combined
/// computation is the one either side intended. Consumers must requalify it.
/// A commit cannot be merged with itself.
pub fn merge(store: &Store<'_>, ours: Pin, theirs: Pin, limit: usize) -> Result<Merged, Error> {
    if ours == theirs {
        return Err(Error::Invalid);
    }
    let base = merge_base(store, ours, theirs, limit)?;
    bring(store, base, ours, theirs, &[ours, theirs])
}
/// Take back what one commit in the history of `ours` changed, and keep what
/// came later. The result is a new commit, and all of the history stays.
///
/// It conflicts where later changes touched the same occurrence or row, or
/// need what would go. Directly after the commit it restores the exact state of
/// its first parent. The limit bounds how many commits are searched, nearest first.
pub fn revert(store: &Store<'_>, ours: Pin, undone: Pin, limit: usize) -> Result<Merged, Error> {
    let undone = revert_if_there(store, ours, undone, limit)?;
    undone.ok_or(Error::Missing)
}
/// The same, or None if that commit is not in this history.
pub(crate) fn revert_if_there(
    store: &Store<'_>,
    ours: Pin,
    undone: Pin,
    limit: usize,
) -> Result<Option<Merged>, Error> {
    if !find_ancestor(store, ours, undone, limit)? {
        return Ok(None);
    }
    // Its history names it.
    let parents = Graph::named(store, undone)?.parents()?;
    let before = parents.first().ok_or(Error::Unsupported)?;
    bring(store, undone, ours, *before, &[ours]).map(Some)
}
/// Apply to ours whatever leads from the base to theirs.
fn bring(
    store: &Store<'_>,
    base: Pin,
    ours: Pin,
    theirs: Pin,
    parents: &[Pin],
) -> Result<Merged, Error> {
    // What the caller named was looked up before.
    let sides = Sides {
        base: Graph::named(store, base)?,
        ours: Graph::named(store, ours)?,
        theirs: Graph::named(store, theirs)?,
    };
    let (mut edits, mut conflicts) = (vec![], vec![]);
    for step in sides.nodes()?.into_iter().chain(sides.rows()?) {
        match step {
            Ok(edit) => edits.push(edit),
            Err(conflict) => conflicts.push(conflict),
        }
    }
    if !conflicts.is_empty() {
        return Ok(Merged::Conflicts(conflicts));
    }
    match commit(store, parents, &edits) {
        Ok(c) => Ok(Merged::Clean(c)),
        // The parents were opened above, so what is missing is a target or a use that
        // one side removed. An object that the store lacks is no conflict.
        Err(e @ (Error::Missing | Error::Invalid)) => {
            Ok(Merged::Conflicts(vec![Conflict::Combined(e)]))
        }
        Err(e) => Err(e),
    }
}
/// An edit that brings one change of theirs into ours, or why it cannot.
type Step = Result<Edit, Conflict>;

struct Sides<'a> {
    base: Graph<'a>,
    ours: Graph<'a>,
    theirs: Graph<'a>,
}
impl<'a> Sides<'a> {
    /// First key word of every changed entry: an occurrence or a row owner.
    fn touched(&self, side: &Graph<'a>, map: Map) -> Result<BTreeSet<Id>, Error> {
        let changes = changed(&self.base, side, map)?;
        Ok(changes.into_iter().map(|d| d.key[0]).collect())
    }
    fn nodes(&self) -> Result<Vec<Step>, Error> {
        let mine = self.touched(&self.ours, Map::Nodes)?;
        let mut out = vec![];
        for id in self.touched(&self.theirs, Map::Nodes)? {
            let key = node_key(id);
            let theirs = self.theirs.lookup(Map::Nodes, &key)?;
            if self.ours.lookup(Map::Nodes, &key)? == theirs {
                continue;
            }
            out.push(match theirs {
                _ if mine.contains(&id) => Err(Conflict::Node(id)),
                Some(value) => Ok(Edit::PutNode(id, Record::decode(value)?.into())),
                None => Ok(Edit::RemoveNode(id)),
            });
        }
        Ok(out)
    }
    fn rows(&self) -> Result<Vec<Step>, Error> {
        let mine = self.touched(&self.ours, Map::Forward)?;
        let mut out = vec![];
        for id in self.touched(&self.theirs, Map::Forward)? {
            let theirs = row(&self.theirs, id)?;
            if encoded(&row(&self.ours, id)?)? == encoded(&theirs)? {
                continue;
            }
            // An absent row and an empty one look alike, so ask about the owner.
            let is_mine =
                mine.contains(&id) || self.base.contains(id)? != self.ours.contains(id)?;
            out.push(if is_mine {
                Err(Conflict::Row(id))
            } else {
                Ok(Edit::SetRow(id, theirs))
            });
        }
        Ok(out)
    }
}
fn row(graph: &Graph<'_>, owner: Id) -> Result<Vec<EdgeDecl>, Error> {
    let uses = graph.uses(owner)?;
    Ok(uses.iter().map(Outgoing::declaration).collect())
}
/// Stored bytes decide equality, so signed zeros stay distinct.
fn encoded(row: &[EdgeDecl]) -> Result<Vec<Vec<u8>>, Error> {
    row.iter().map(EdgeDecl::encode).collect()
}
