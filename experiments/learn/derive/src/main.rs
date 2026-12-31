//! LEARN-DERIVE-001. Only this binary supplies arithmetic. Core schedules every call.
use knotrail::{ordered2::*, Id, Pin};
use knotrail_learn::replay::reopen;
use serde::Deserialize;
use serde_json::{json, Value as Json};
use std::{
    collections::BTreeSet,
    io::{self, BufRead},
    path::Path,
};

mod execution;
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
const BRANCH: &str = "derive";
fn hex(p: Pin) -> String {
    p.iter().map(|b| format!("{b:02x}")).collect()
}

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "lowercase", deny_unknown_fields)]
enum Request {
    Create { nodes: Vec<Declaration> },
    Read { pin: String },
    Edit { pin: String, changes: Vec<Change> },
    Restore { pin: String, from: String },
}
#[derive(Deserialize)]
#[serde(untagged, deny_unknown_fields)]
enum Declaration {
    Literal { id: Id, value: i64 },
    Step { id: Id, op: String, inputs: [Id; 2] },
}
#[derive(Deserialize)]
#[serde(untagged, deny_unknown_fields)]
enum Change {
    Literal { literal: Id, value: i64 },
    Producer { producer: Id, enabled: bool },
    Use { r#use: Id, enabled: bool },
    Source { r#use: Id, source: Id },
}

fn literal(id: Id, value: i64) -> Result<Edit> {
    Ok(Edit::PutNode(
        id,
        Body::new("literal", id, &[("value", Value::Int(value))])?,
    ))
}
fn producer(id: Id, op: &str, enabled: bool) -> Result<Edit> {
    if !matches!(op, "add" | "sub" | "mul") {
        return Err("unsupported operation".into());
    }
    Ok(Edit::PutNode(
        id,
        Body::new(op, id, &[("enabled", Value::Bool(enabled))])?,
    ))
}
fn edge(id: Id, target: Id, enabled: bool) -> Result<EdgeDecl> {
    Ok(EdgeDecl {
        id,
        target,
        port: 0,
        weight: 1.,
        body: Body::new(if enabled { "read" } else { "blocked" }, id, &[])?,
    })
}
fn initial(nodes: Vec<Declaration>) -> Result<Vec<Edit>> {
    if nodes.is_empty() {
        return Err("no occurrences".into());
    }
    let mut seen = BTreeSet::new();
    let mut edits = vec![];
    for node in nodes {
        let id = match node {
            Declaration::Literal { id, value } => {
                edits.push(literal(id, value)?);
                id
            }
            Declaration::Step { id, op, inputs } => {
                let first = id.checked_mul(2).ok_or("id out of range")?;
                edits.push(producer(id, &op, true)?);
                edits.push(Edit::SetRow(
                    id,
                    vec![
                        edge(first, inputs[0], true)?,
                        edge(first + 1, inputs[1], true)?,
                    ],
                ));
                id
            }
        };
        if id == 0 || !seen.insert(id) {
            return Err("invalid or repeated occurrence".into());
        }
    }
    Ok(edits)
}

fn revise(graph: &Graph<'_>, changes: Vec<Change>) -> Result<Vec<Edit>> {
    let mut edits = vec![];
    let mut seen = BTreeSet::new();
    for change in changes {
        let edit = match change {
            Change::Literal { literal: id, value } => {
                if graph.get(id)?.record.label != "literal" {
                    return Err("not a literal".into());
                }
                literal(id, value)?
            }
            Change::Producer {
                producer: id,
                enabled,
            } => producer(id, graph.get(id)?.record.label, enabled)?,
            Change::Use { r#use: id, enabled } => {
                Edit::ReplaceEdge(edge(id, graph.edge(id)?.target, enabled)?)
            }
            Change::Source { r#use: id, source } => {
                Edit::ReplaceEdge(edge(id, source, graph.edge(id)?.record.label == "read")?)
            }
        };
        let key = match &edit {
            Edit::PutNode(id, _) => (0, *id),
            Edit::ReplaceEdge(e) => (1, e.id),
            _ => unreachable!(),
        };
        if !seen.insert(key) {
            return Err("repeated change".into());
        }
        edits.push(edit);
    }
    Ok(edits)
}

fn restore(graph: &Graph<'_>) -> Result<Vec<Edit>> {
    let mut edits = vec![];
    for node in graph.nodes()? {
        let r = node.record;
        edits.push(Edit::PutNode(
            node.id,
            Body::new(r.label, r.origin, &r.properties().collect::<Vec<_>>())?,
        ));
        for e in graph.row(node.id)?.uses() {
            edits.push(Edit::ReplaceEdge(e.declaration()));
        }
    }
    Ok(edits)
}

fn process(path: &Path, request: Request) -> Result<Json> {
    let mut repo = None;
    let mut store = if matches!(&request, Request::Create { .. }) {
        if path.exists() {
            return Err("repository already exists".into());
        }
        Store::new()
    } else {
        let file = Repository::open(path, Durability::Device)?;
        let loaded = file.load(Verify::Now)?;
        repo = Some(file);
        loaded
    };
    let mut expected = None;
    let (parent, edits) = match request {
        Request::Read { pin } => return execution::receipt(&store, &reopen(&store, &pin)?),
        Request::Create { nodes } => (None, initial(nodes)?),
        Request::Edit { pin, changes } => {
            let graph = reopen(&store, &pin)?;
            (Some(graph.commit()), revise(&graph, changes)?)
        }
        Request::Restore { pin, from } => {
            let source = reopen(&store, &from)?;
            expected = Some(source.state());
            (Some(reopen(&store, &pin)?.commit()), restore(&source)?)
        }
    };
    if let Some(file) = &repo {
        if file.head(BRANCH)? != parent {
            return Err("stale parent".into());
        }
    }
    let next = commit(&store, parent.as_slice(), &edits)?;
    let current = next.clone().admit(&mut store)?;
    let graph = reopen(&store, &hex(current))?;
    if expected.is_some_and(|s| s != graph.state()) {
        return Err("restore mismatch".into());
    }
    if let Some(p) = parent {
        if graph.state() == Graph::open(&store, p)?.state() {
            return Err("no change".into());
        }
    }
    let report = execution::receipt(&store, &graph)?;
    let mut file = match repo {
        Some(r) => r,
        None => Repository::create(path, Durability::Device)?,
    };
    file.publish(BRANCH, &next, &[])?;
    Ok(report)
}

fn main() -> Result<()> {
    let path = std::env::args_os()
        .nth(1)
        .ok_or("usage: learn-derive PATH")?;
    for line in io::stdin().lock().lines() {
        let result = serde_json::from_str(&line?)
            .map_err(Into::into)
            .and_then(|req| process(Path::new(&path), req));
        println!(
            "{}",
            result.unwrap_or_else(|e| json!({"ok":false,"error":e.to_string()}))
        );
    }
    Ok(())
}
