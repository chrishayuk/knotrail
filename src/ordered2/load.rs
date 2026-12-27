//! Complete graphs in, whatever they come from.
use super::{
    assemble::Assembler,
    commit::Commit,
    edge::EdgeDecl,
    record::Body,
    schema::{node_key, slot_key},
    store::{Stage, Store},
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
    let (mut stage, mut graph) = (Stage::new(store), Assembler::new());
    for row in rows {
        let (id, body, uses) = row?;
        graph.node(&mut stage, node_key(id), body.as_bytes())?;
        for (slot, edge) in uses.iter().enumerate() {
            graph.edge(&mut stage, slot_key(id, slot), &edge.encode()?)?;
        }
    }
    let roots = graph.finish(&mut stage)?;
    let mut changes = Writer::object(Kind::Import);
    changes.raw(&source);
    Ok(Commit::seal(stage, &[], &roots, changes.finish()))
}
/// The source named by an import record.
pub(crate) fn source(changes: &[u8]) -> Result<Pin, Error> {
    let mut r = Reader::object(changes, Kind::Import)?;
    let root = r.pin()?;
    r.finish()?;
    Ok(root)
}
