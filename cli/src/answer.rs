//! One shape for what is said about a graph, on the command line and in
//! Workbench.
use crate::{checked, hex, Result};
use knotrail::{
    cypher,
    ordered2::{Graph, Occurrence, Outgoing, Record, Value as Property},
    Error, Found, Limits, Pin, Unanswered,
};
use serde_json::{json, Value};
use std::str::FromStr;

/// Most visits that a query may take.
pub const VISITS: usize = 100_000;
/// Most uses that a query may read. Each visit reads up to 16 again and longer
/// rows are read once, so in a graph of eight million uses it is never reached.
const READS: usize = 10_000_000;

pub fn number<T: FromStr>(text: &str, what: &str) -> Result<T> {
    text.parse()
        .map_err(|_| format!("expected {what}, not {text:?}"))
}
pub fn unreadable(commit: Pin) -> impl Fn(Error) -> String {
    move |e| format!("commit {} cannot be read: {e}", hex(commit))
}
/// A commit with its parents and what is in its graph.
pub fn summary(graph: &Graph<'_>) -> Result<Value> {
    let commit = graph.commit();
    let (occurrences, uses) = graph.counts().map_err(unreadable(commit))?;
    let parents = graph.parents().map_err(unreadable(commit))?;
    Ok(json!({
        "commit": hex(commit),
        "parents": parents.into_iter().map(hex).collect::<Vec<_>>(),
        "state": hex(graph.state()),
        "occurrences": occurrences,
        "uses": uses,
    }))
}
/// Run a text of the Cypher subset within a number of visits.
pub fn query(graph: &Graph<'_>, visits: &str, text: &str) -> Result<Value> {
    let visits = number(visits, "a number of visits")?;
    if visits > VISITS {
        return Err(format!("a query may take at most {VISITS} visits"));
    }
    let limits = Limits {
        visits,
        reads: READS,
    };
    let answer = checked(cypher::parse(text))?.run(graph, limits);
    let answer = answer.map_err(|e| match e {
        Unanswered::Graph(Error::Limit) => format!("the query needs more than {visits} visits"),
        Unanswered::Graph(e) => unreadable(graph.commit())(e),
        e => e.to_string(),
    })?;
    let result = match answer.found {
        Found::Count(paths) => json!(paths),
        Found::Ids(ids) => ids.iter().map(|id| json!(id.to_string())).collect(),
        Found::Nodes(nodes) => nodes.iter().map(occurrence).collect(),
    };
    Ok(json!({
        "commit": hex(answer.commit),
        "query": text,
        "visits": answer.visits,
        "reads": answer.reads,
        "result": result,
    }))
}
pub fn occurrence(node: &Occurrence<'_>) -> Value {
    let mut found = declaration(node.record);
    found["id"] = json!(node.id.to_string());
    found
}
/// Numbers of 64 bits are text, because JavaScript would round them.
pub fn declaration(record: Record<'_>) -> Value {
    let properties = record.properties().map(|(name, value)| {
        let (kind, value) = match value {
            Property::Bool(value) => ("bool", json!(value)),
            Property::Int(value) => ("int", json!(value.to_string())),
            Property::Uint(value) => ("uint", json!(value.to_string())),
            Property::Float(value) => ("float", json!(value.to_string())),
            Property::Text(value) => ("text", json!(value)),
            Property::Bytes(value) => ("bytes", json!(digits(value))),
            Property::Resource(pin, length) => (
                "resource",
                json!({"pin": hex(pin), "length": length.to_string()}),
            ),
        };
        json!({"name": name, "type": kind, "value": value})
    });
    json!({
        "label": record.label,
        "origin": record.origin.to_string(),
        "properties": properties.collect::<Vec<_>>(),
    })
}
fn digits(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}
pub fn usage(edge: &Outgoing<'_>) -> Value {
    let mut found = declaration(edge.record);
    found["id"] = json!(edge.id.to_string());
    found["owner"] = json!(edge.owner.to_string());
    found["slot"] = json!(edge.slot);
    found["target"] = json!(edge.target.to_string());
    found["port"] = json!(edge.port);
    found["weight"] = json!(edge.weight.to_string());
    found
}
