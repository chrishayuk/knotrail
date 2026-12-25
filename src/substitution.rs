//! Experimental fixed-interface substitution over ordered2.
//! The consumer owns evaluation, evidence and the acceptance predicate.
//! Callbacks must be side-effect free. Only publication is transactional.
use crate::{
    ordered2::{commit, diff, Edit, Failure, Graph, Repository, Verify},
    snapshot::{Error, Id, Pin},
};
use std::collections::BTreeSet;

/// An external connection. Read its full declaration using the edge ID
/// on the pinned graph. Parallel uses retain distinct slots and IDs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Connection {
    /// Consumer occurrence.
    pub owner: Id,
    /// Ordered input position.
    pub slot: usize,
    /// Stable use identity.
    pub edge: Id,
    /// Producer occurrence.
    pub target: Id,
    /// Producer output position.
    pub port: u32,
}
/// Structural cut sorted by consumer and slot. Does not include any
/// implicit dependencies supplied by consumer code.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Boundary {
    /// Region consumers reading outside producers.
    pub inputs: Vec<Connection>,
    /// External consumers reading region producers.
    pub outputs: Vec<Connection>,
}
/// Discover both sides without collapsing parallel uses.
pub fn boundary(graph: &Graph<'_>, region: &BTreeSet<Id>) -> Result<Boundary, Error> {
    if region.is_empty() {
        return Err(Error::Invalid);
    }
    let mut b = Boundary {
        inputs: vec![],
        outputs: vec![],
    };
    let connection = |e: crate::ordered2::Outgoing<'_>| Connection {
        owner: e.owner,
        slot: e.slot,
        edge: e.id,
        target: e.target,
        port: e.port,
    };
    for &id in region {
        graph.get(id)?;
        for &e in graph.row(id)?.uses() {
            if !region.contains(&e.target) {
                b.inputs.push(connection(e));
            }
        }
        for u in graph.incoming(id)? {
            if !region.contains(&u.owner) {
                b.outputs.push(connection(graph.edge(u.edge)?));
            }
        }
    }
    b.outputs.sort_unstable();
    Ok(b)
}
/// Both observations survive a negative verdict. The candidate pin is
/// readable from the repository only after successful publication.
#[derive(Debug)]
pub struct Comparison<T> {
    /// Original branch head.
    pub original: Pin,
    /// Proposed child commit.
    pub candidate: Pin,
    /// External connections shared by both versions.
    pub boundary: Boundary,
    /// Original execution evidence.
    pub before: T,
    /// Candidate execution evidence.
    pub after: T,
    /// Whether the repository acknowledged the child.
    pub published: bool,
}
/// Compare a privately staged revision with its parent. Only changes to
/// existing region bodies and entirely internal uses are allowed. Use the
/// same immutable input panel and a fresh session for each callback.
/// Rejection and evaluation failure perform no write. A competing writer
/// causes publication to fail. After a database error check the actual head.
pub fn substitute<T>(
    repo: &mut Repository,
    branch: &str,
    expected: Pin,
    region: &BTreeSet<Id>,
    edits: &[Edit],
    evaluate: impl Fn(&Graph<'_>, &Boundary) -> Result<T, Failure>,
    accept: impl FnOnce(&T, &T) -> bool,
) -> Result<Comparison<T>, Failure> {
    if repo.head(branch)? != Some(expected) {
        return Err(Error::Stale.into());
    }
    let mut store = repo.load(Verify::Now)?;
    let old = Graph::open(&store, expected)?;
    let cut = boundary(&old, region)?;
    for edit in edits {
        match edit {
            Edit::PutNode(id, _) if region.contains(id) => (),
            Edit::ReplaceEdge(e) if region.contains(&e.target) => {
                let prior = old.edge(e.id)?;
                if !region.contains(&prior.owner) || !region.contains(&prior.target) {
                    return Err(Error::Invalid.into());
                }
            }
            _ => return Err(Error::Unsupported.into()),
        }
    }
    let next = commit(&store, &[expected], edits)?;
    let candidate = next.clone().admit(&mut store)?;
    let a = Graph::open(&store, expected)?;
    let b = Graph::open(&store, candidate)?;
    if a.state() == b.state() || boundary(&b, region)? != cut {
        return Err(Error::Invalid.into());
    }
    let before = evaluate(&a, &cut)?;
    let after = evaluate(&b, &cut)?;
    let published = accept(&before, &after);
    if published {
        repo.publish(branch, &next)?;
    }
    Ok(Comparison {
        original: expected,
        candidate,
        boundary: cut,
        before,
        after,
        published,
    })
}

/// Compensate an accepted substitution, including after restart. The old
/// state is restored as a new child. Both previous commits stay readable.
/// Refuse a moved head, a different parent or a non-reversible edit.
pub fn rollback(
    repo: &mut Repository,
    branch: &str,
    expected: Pin,
    parent: Pin,
) -> Result<Pin, Failure> {
    if repo.head(branch)? != Some(expected) {
        return Err(Error::Stale.into());
    }
    let mut store = repo.load(Verify::Now)?;
    let current = Graph::open(&store, expected)?;
    if current.parents()? != [parent] {
        return Err(Error::Stale.into());
    }
    let old = Graph::open(&store, parent)?;
    let target = old.state();
    let delta = diff(&old, &current)?;
    let mut undo = vec![];
    for change in delta.nodes {
        let node = change.before.ok_or(Error::Unsupported)?;
        change.after.ok_or(Error::Unsupported)?;
        undo.push(Edit::PutNode(node.id, node.record.into()));
    }
    for change in delta.edges {
        let edge = change.before.ok_or(Error::Unsupported)?;
        change.after.ok_or(Error::Unsupported)?;
        undo.push(Edit::ReplaceEdge(edge.declaration()));
    }
    let back = commit(&store, &[expected], &undo)?;
    let pin = back.clone().admit(&mut store)?;
    if Graph::open(&store, pin)?.state() != target {
        return Err(Error::Invalid.into());
    }
    repo.publish(branch, &back)
}
