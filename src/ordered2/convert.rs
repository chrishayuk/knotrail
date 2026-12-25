//! Exchange with the `ordered1` snapshot profile.
use super::{
    assemble::{assemble, Entries},
    commit::Commit,
    edge::EdgeDecl,
    record::{Body, Value},
    schema::{node_key, slot_key},
    store::{Stage, Store},
    view::{Graph, Occurrence},
    wire::{Kind, Reader, Writer},
};
use crate::snapshot::{encode, Edge, Error, Node, Pin, Snapshot};

/// Property holding the integer that every `ordered1` node carries.
const NODE_VALUE: &str = "value";

/// Convert a verified `ordered1` snapshot into a parentless commit.
///
/// Edge IDs count from one in owner and slot order. That correspondence is
/// defined by this import and recorded with the source root.
pub fn import(store: &Store<'_>, source: Snapshot<'_>) -> Result<Commit, Error> {
    let (n, e) = source.counts();
    let (mut nodes, mut forward) = (Entries::with_capacity(n), Entries::with_capacity(e));
    for node in source.nodes() {
        let value = [(NODE_VALUE, Value::Int(node.value))];
        let body = Body::new(node.label, node.origin, &value)?;
        nodes.push((node_key(node.id), body.as_bytes().to_vec()));
        for u in source.row(node.id)?.uses() {
            let edge = EdgeDecl {
                id: forward.len() as u64 + 1,
                target: u.edge.target,
                port: u.edge.port,
                weight: u.edge.weight,
                body: Body::new(u.edge.role, u.edge.origin, &[])?,
            };
            forward.push((slot_key(node.id, u.slot), edge.encode()?));
        }
    }
    let mut stage = Stage::new(store);
    let roots = assemble(&mut stage, &nodes, &forward)?;
    let mut changes = Writer::object(Kind::Import);
    changes.raw(&source.root());
    Ok(Commit::seal(stage, &[], &roots, changes.finish()))
}
/// The `ordered1` root named by an import record.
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
