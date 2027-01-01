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

/// One occurrence with its complete ordered row, ready to store.
pub type Declared = (Id, Body, Vec<EdgeDecl>);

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
    let (roots, changes) = give(Assembler::new(), &mut stage, source, rows)?;
    Ok(Commit::seal(stage, &[], &roots, changes))
}
/// Give every object of such a graph to a sink, children first. What is left are its roots
/// and the import record. If the sink fails, this ends early with [`Error::Incomplete`],
/// and the sink knows why.
pub(super) fn give(
    mut graph: Assembler<'_, '_>,
    sink: &mut impl Sink,
    source: Pin,
    rows: impl IntoIterator<Item = Result<Declared, Error>>,
) -> Result<(Roots, Vec<u8>), Error> {
    for row in rows {
        let (id, body, uses) = row?;
        graph.node(sink, node_key(id), body.as_bytes())?;
        for (slot, edge) in uses.iter().enumerate() {
            graph.edge(sink, slot_key(id, slot), &edge.encode()?)?;
        }
        if sink.has_failed() {
            return Err(Error::Incomplete);
        }
    }
    let roots = graph.finish(sink)?;
    let mut changes = Writer::object(Kind::Import);
    changes.raw(&source);
    Ok((roots, changes.finish()))
}
/// The source named by an import record.
pub(crate) fn source(changes: &[u8]) -> Result<Pin, Error> {
    let mut r = Reader::object(changes, Kind::Import)?;
    let root = r.pin()?;
    r.finish()?;
    Ok(root)
}
