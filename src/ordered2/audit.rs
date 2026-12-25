//! Independent verification by complete reconstruction.
use super::{
    assemble::{assemble, Entries},
    commit::replay,
    convert, edit,
    header::Header,
    history::ancestry,
    schema::{Map, Roots, START},
    store::{Objects, Stage, Store},
    tree,
    view::Graph,
};
use crate::snapshot::{Error, Pin};
use std::collections::BTreeSet;

/// Rebuild a commit's complete graph from its declarations and forward rows
/// and require the same state identity. This checks references, slot order,
/// both derived indexes and the canonical shape of every map. Returns the
/// number of occurrences and uses.
pub fn audit(store: &Store<'_>, commit: Pin) -> Result<(u64, u64), Error> {
    let g = Graph::open(store, commit)?;
    let entries = |map| -> Result<Entries, Error> {
        let mut out = vec![];
        g.scan(map, &START, |key, value| {
            out.push((key, value.to_vec()));
            Ok(true)
        })?;
        Ok(out)
    };
    // An empty store forces reconstruction without consulting stored chunks.
    let blank = Store::new();
    let rebuilt = assemble(
        &mut Stage::new(&blank),
        &entries(Map::Nodes)?,
        &entries(Map::Forward)?,
    )?;
    if rebuilt != *g.roots() {
        return Err(Error::Invalid);
    }
    // Reconstruction proves the roots. Reading proves the index bodies exist.
    let mut seen = BTreeSet::new();
    for map in Map::ALL {
        tree::reach(store, map.shape(), &g.roots()[map], &mut seen)?;
    }
    g.counts()
}
/// Audit every ancestor and replay its recorded changes on its first parent.
/// Returns the number of commits. The caller supplies a trusted tip.
pub fn verify_history(store: &Store<'_>, tip: Pin, limit: usize) -> Result<usize, Error> {
    let commits = ancestry(store, &[tip], limit)?;
    for (pin, header) in &commits {
        audit(store, *pin)?;
        check_changes(store, header)?;
    }
    Ok(commits.len())
}
fn check_changes(store: &Store<'_>, header: &Header) -> Result<(), Error> {
    let changes = store.get(&header.changes)?;
    // An import names an external source and has no edits to replay.
    if header.parents.is_empty() && convert::source(changes).is_ok() {
        return Ok(());
    }
    let edits = edit::decode(changes)?;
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
            Body, Commit, EdgeDecl, Edit, Verify,
        },
        snapshot::Id,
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
