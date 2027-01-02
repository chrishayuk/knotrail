//! Independent verification by complete reconstruction.
#[cfg(feature = "dense")]
use super::apply::apply_bare;
use super::{
    assemble::Assembler,
    commit::replay,
    edit,
    header::Header,
    history::ancestry,
    load,
    schema::{Map, Roots, START},
    store::{Digests, Objects, Stage, Store},
    tree::Key,
    view::Graph,
};
use crate::{Error, Pin};

/// Rebuild a commit's complete graph from its declarations and forward rows
/// and require the same state identity. This checks references, slot order,
/// both derived indexes and the canonical shape of every map. Returns the
/// number of occurrences and uses.
///
/// An index that the repository leaves out has the right root all the same.
///
/// What is read from a repository is not kept, so this holds about 24 bytes for each use and
/// not the graph, if the store was loaded with [`Verify::OnRead`](super::Verify::OnRead).
pub fn audit(store: &Store<'_>, commit: Pin) -> Result<(u64, u64), Error> {
    check(store, commit, |g, map, each| g.pass(map, each))
}
/// What is done with each entry of a map.
type Each<'e> = &'e mut dyn FnMut(Key, &[u8]) -> Result<(), Error>;
/// `read` goes through every entry of a map in order.
fn check(
    store: &Store<'_>,
    commit: Pin,
    read: impl Fn(&Graph<'_>, Map, Each<'_>) -> Result<(), Error>,
) -> Result<(u64, u64), Error> {
    let g = Graph::open(store, commit)?;
    let (mut graph, mut sink) = (Assembler::new(), Digests);
    read(&g, Map::Nodes, &mut |key, value| {
        graph.node(&mut sink, key, value)
    })?;
    read(&g, Map::Forward, &mut |key, value| {
        graph.edge(&mut sink, key, value)
    })?;
    if graph.finish(&mut sink)? != *g.roots() {
        return Err(Error::Invalid);
    }
    // Reconstruction proves both index roots. Reading proves their bodies
    // are present, unless one is left out.
    for map in [Map::Reverse, Map::Edges] {
        match read(&g, map, &mut |_, _| Ok(())) {
            Err(Error::Unindexed) => {}
            read => read?,
        }
    }
    g.counts()
}
/// Audit every ancestor and replay its recorded changes on its first parent.
/// Returns the number of commits. The caller supplies a trusted tip.
///
/// If an index is left out, this needs none: what a change of uses would ask of it is found
/// by one more walk through the rows of its parent.
///
/// What is read from a repository is kept, since the commits share most of it. Without a
/// limit it stays in the store, so this holds the graphs of the history, unlike [`audit`].
/// With [`Store::hold_at_most`] it is kept apart, up to a quarter of the limit, and given up
/// when that is full: then what later commits share is read again.
pub fn verify_history(store: &Store<'_>, tip: Pin, limit: usize) -> Result<usize, Error> {
    let mut aside = store.aside();
    let commits = ancestry(aside.as_ref().unwrap_or(store), &[tip], limit)?;
    for (pin, header) in &commits {
        if aside.as_ref().is_some_and(Store::is_full) {
            aside = store.aside();
        }
        let reading = aside.as_ref().unwrap_or(store);
        check(reading, *pin, |g, map, each| {
            g.scan(map, &START, |key, value| each(key, value).map(|()| true))
        })?;
        check_changes(reading, header)?;
    }
    Ok(commits.len())
}
fn check_changes(store: &Store<'_>, header: &Header) -> Result<(), Error> {
    let changes = store.get(&header.changes)?;
    // An import names an external source and has no edits to replay.
    if header.parents.is_empty() && load::source(changes).is_ok() {
        return Ok(());
    }
    let edits = edit::decode(changes)?;
    #[cfg(feature = "dense")]
    if let Some(parent) = header.parents.first() {
        if [Map::Reverse, Map::Edges]
            .iter()
            .any(|map| store.may_lack(*map))
        {
            // The audit of each of the two has built both indexes from the rows.
            let base = Graph::named(store, *parent)?;
            let again = apply_bare(&mut Stage::new(store), &base, &edits)?;
            let roots = Roots::load(store, &header.state)?;
            return (again == [roots[Map::Nodes], roots[Map::Forward]])
                .then_some(())
                .ok_or(Error::Invalid);
        }
    }
    let mut stage = Stage::new(store);
    let again = replay(&mut stage, store, header.parents.first(), &edits)?;
    (again == Roots::load(store, &header.state)?)
        .then_some(())
        .ok_or(Error::Invalid)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        ordered2::{
            commit, compact,
            schema::{edge_key, use_key},
            tree, Body, Commit, EdgeDecl, Edit, Verify,
        },
        Id,
    };

    fn chain(store: &mut Store<'_>, len: Id) -> Pin {
        let op = |i| Edit::PutNode(i, Body::new("Op", i, &[]).unwrap());
        let link = |i| {
            let body = Body::new("USES", 1, &[]).unwrap();
            let edge = EdgeDecl {
                id: i,
                target: i - 1,
                port: 0,
                weight: 1.0,
                body,
            };
            Edit::InsertEdge(i, 0, edge)
        };
        let edits: Vec<_> = (1..=len).map(op).chain((2..=len).map(link)).collect();
        commit(store, &[], &edits).unwrap().admit(store).unwrap()
    }
    /// A writer that omits one derived entry produces objects with valid
    /// digests. Only reconstruction can refuse them.
    #[test]
    fn audit_refuses_a_resealed_incomplete_index() {
        let mut store = Store::new();
        let good = chain(&mut store, 300);
        assert_eq!(audit(&store, good), Ok((300, 299)));
        let g = Graph::open(&store, good).unwrap();
        for (map, key) in [
            (Map::Reverse, use_key(9, 10, 10)),
            (Map::Edges, edge_key(10)),
        ] {
            let mut stage = Stage::new(&store);
            let mut roots = *g.roots();
            let gone = tree::Changes::from([(key, None)]);
            roots[map] = tree::update(&mut stage, &store, map.shape(), &roots[map], gone).unwrap();
            let forged = Commit::seal(stage, &[good], &roots, edit::encode(&[]).unwrap());
            let mut copy = Store::new();
            for s in [&compact(&store, &[good], 9).unwrap(), forged.segment()] {
                copy.attach(s.bytes().to_vec(), s.pin(), Verify::Now)
                    .unwrap();
            }
            assert!(Graph::open(&copy, forged.pin()).unwrap().row(10).is_ok());
            assert_eq!(audit(&copy, forged.pin()), Err(Error::Invalid));
            assert!(verify_history(&copy, forged.pin(), 9).is_err());
            assert_eq!(audit(&copy, good), Ok((300, 299)));
        }
    }
}
