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
use crate::{
    snapshot::{encode, Edge, Node, Snapshot, Use},
    Error, Id, Pin,
};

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
        let edge = |u: Use<'_>| {
            last += 1;
            declare_use(last, &u.edge)
        };
        let row = source.row(node.id)?;
        let uses = row.uses().map(edge).collect::<Result<_, Error>>()?;
        Ok((node.id, declare(&node)?, uses))
    });
    load(store, source.root(), rows)
}
/// What an `ordered1` node becomes.
pub(crate) fn declare(node: &Node<'_>) -> Result<Body, Error> {
    let value = [(NODE_VALUE, Value::Int(node.value))];
    Body::new(node.label, node.origin, &value)
}
/// What an `ordered1` edge becomes under an ID.
pub(crate) fn declare_use(id: Id, edge: &Edge<'_>) -> Result<EdgeDecl, Error> {
    Ok(EdgeDecl {
        id,
        target: edge.target,
        port: edge.port,
        weight: edge.weight,
        body: Body::new(edge.role, edge.origin, &[])?,
    })
}
/// The source named by an import record.
pub(crate) fn source(changes: &[u8]) -> Result<Pin, Error> {
    let mut r = Reader::object(changes, Kind::Import)?;
    let root = r.pin()?;
    r.finish()?;
    Ok(root)
}
/// Encode a graph as an `ordered1` snapshot. Edge IDs are not part of it.
///
/// That profile gives each occurrence one number and a use nothing but its
/// weight. So every occurrence must have the property `value` as
/// [`Value::Int`] and no other, and no use may have any. Other properties are
/// refused as unsupported, a label or role that is too long for the profile as
/// invalid, and a snapshot over the limit in bytes as over the limit.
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
