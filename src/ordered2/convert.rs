//! Complete graphs in and out, including the `ordered1` snapshot profile.
use super::{
    assemble::Assembler,
    commit::Commit,
    edge::EdgeDecl,
    record::{Body, Value},
    schema::{node_key, slot_key},
    store::{Stage, Store},
    view::{Graph, Occurrence},
    wire::{Kind, Reader, Writer},
};
use crate::snapshot::{encode, Edge, Error, Id, Node, Pin, Snapshot, Use};

/// Property holding the integer that every `ordered1` node carries.
const NODE_VALUE: &str = "value";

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
/// Convert a verified `ordered1` snapshot into a parentless commit.
///
/// Edge IDs count from one in owner and slot order. That correspondence is
/// defined by this import and recorded with the source root.
pub fn import(store: &Store<'_>, source: Snapshot<'_>) -> Result<Commit, Error> {
    let mut last = 0;
    let rows = source.nodes().map(|node| {
        let value = [(NODE_VALUE, Value::Int(node.value))];
        let body = Body::new(node.label, node.origin, &value)?;
        let edge = |u: Use<'_>| {
            last += 1;
            Ok(EdgeDecl {
                id: last,
                target: u.edge.target,
                port: u.edge.port,
                weight: u.edge.weight,
                body: Body::new(u.edge.role, u.edge.origin, &[])?,
            })
        };
        let row = source.row(node.id)?;
        let uses = row.uses().map(edge).collect::<Result<_, Error>>()?;
        Ok((node.id, body, uses))
    });
    load(store, source.root(), rows)
}
/// The source named by an import record.
pub(crate) fn source(changes: &[u8]) -> Result<Pin, Error> {
    let mut r = Reader::object(changes, Kind::Import)?;
    let root = r.pin()?;
    r.finish()?;
    Ok(root)
}
/// Encode a graph as an `ordered1` snapshot. Refuses any content that profile
/// cannot express. Edge IDs are not part of `ordered1`.
pub fn export(graph: &Graph<'_>, parent: Pin, limit: usize) -> Result<Vec<u8>, Error> {
    let nodes = graph.nodes()?;
    let rows = nodes
        .iter()
        .map(|n| Ok((node(n)?, edges(graph, n)?)))
        .collect::<Result<Vec<_>, Error>>()?;
    let rows: Vec<_> = rows.iter().map(|(n, e)| (*n, e.as_slice())).collect();
    encode(&rows, parent, limit)
}
fn node<'a>(n: &Occurrence<'a>) -> Result<Node<'a>, Error> {
    let mut properties = n.record.properties();
    match (properties.next(), properties.next()) {
        (Some((NODE_VALUE, Value::Int(value))), None) => Ok(Node {
            id: n.id,
            label: n.record.label,
            value,
            origin: n.record.origin,
        }),
        _ => Err(Error::Unsupported),
    }
}
fn edges<'a>(graph: &Graph<'a>, owner: &Occurrence<'_>) -> Result<Vec<Edge<'a>>, Error> {
    let uses = graph.uses(owner.id)?;
    if uses.iter().any(|u| u.record.properties().next().is_some()) {
        return Err(Error::Unsupported);
    }
    let edge = |u: &super::Outgoing<'a>| Edge {
        target: u.target,
        port: u.port,
        role: u.record.label,
        weight: u.weight,
        origin: u.record.origin,
    };
    Ok(uses.iter().map(edge).collect())
}
