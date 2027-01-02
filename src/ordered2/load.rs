//! Complete graphs in, whatever they come from.
use super::{
    assemble::Assembler,
    commit::Commit,
    edge::EdgeDecl,
    record::Body,
    schema::{node_key, slot_key, Roots},
    store::{Sink, Stage, Store},
    wire::{Kind, Reader, Writer},
};
use crate::{Error, Id, Pin};
use std::iter::once;

/// One occurrence with its complete ordered row, ready to store.
pub type Declared = (Id, Body, Vec<EdgeDecl>);

/// A part of a complete graph that is given piece by piece, so that no row has to be in
/// memory as a whole.
#[derive(Clone, Debug, PartialEq)]
pub enum Piece {
    /// The next occurrence. IDs ascend.
    Node(Id, Body),
    /// The next use of the occurrence that came last, in the order of its row.
    Use(EdgeDecl),
}
/// The pieces of complete rows.
pub(super) fn pieces(
    rows: impl IntoIterator<Item = Result<Declared, Error>>,
) -> impl Iterator<Item = Result<Piece, Error>> {
    rows.into_iter().flat_map(|row| {
        let (first, uses) = match row {
            Ok((id, body, uses)) => (Ok(Piece::Node(id, body)), uses),
            Err(e) => (Err(e), vec![]),
        };
        once(first).chain(uses.into_iter().map(|edge| Ok(Piece::Use(edge))))
    })
}

/// Build a parentless commit from a complete graph in ascending ID order.
///
/// Rows are encoded as they arrive, which suits graphs far larger than a
/// batch of edits. The commit records the digest that names the source.
/// History checks cannot replay it without that source.
pub fn load(
    store: &Store<'_>,
    source: Pin,
    rows: impl IntoIterator<Item = Result<Declared, Error>>,
) -> Result<Commit, Error> {
    let mut stage = Stage::new(store);
    let (roots, changes) = give(Assembler::new(), &mut stage, source, pieces(rows))?;
    Ok(Commit::seal(stage, &[], &roots, changes))
}
/// Give every object of such a graph to a sink, children first. What is left are its roots
/// and the import record. If the sink fails, this ends early with [`Error::Incomplete`],
/// and the sink knows why.
pub(super) fn give(
    mut graph: Assembler<'_, '_>,
    sink: &mut impl Sink,
    source: Pin,
    pieces: impl IntoIterator<Item = Result<Piece, Error>>,
) -> Result<(Roots, Vec<u8>), Error> {
    feed(&mut graph, sink, pieces)?;
    Ok((graph.finish(sink)?, import(source)))
}
/// The record of a graph that came from this source.
pub(super) fn import(source: Pin) -> Vec<u8> {
    let mut changes = Writer::object(Kind::Import);
    changes.raw(&source);
    changes.finish()
}
/// Add all pieces to a graph that is being built.
pub(super) fn feed(
    graph: &mut Assembler<'_, '_>,
    sink: &mut impl Sink,
    pieces: impl IntoIterator<Item = Result<Piece, Error>>,
) -> Result<(), Error> {
    // The occurrence that came last, and how many of its uses did.
    let mut row = None;
    for piece in pieces {
        match piece? {
            Piece::Node(id, body) => {
                graph.node(sink, node_key(id), body.as_bytes())?;
                row = Some((id, 0));
            }
            Piece::Use(edge) => {
                let (id, slot) = row.as_mut().ok_or(Error::Invalid)?;
                graph.edge(sink, slot_key(*id, *slot), &edge.encode()?)?;
                *slot += 1;
            }
        }
        if sink.has_failed() {
            return Err(Error::Incomplete);
        }
    }
    Ok(())
}
/// The source named by an import record.
pub(crate) fn source(changes: &[u8]) -> Result<Pin, Error> {
    let mut r = Reader::object(changes, Kind::Import)?;
    let root = r.pin()?;
    r.finish()?;
    Ok(root)
}
