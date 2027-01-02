//! Carries ordered1 revisions over to commits.
use crate::old::Old;
use knotrail::{
    ordered2::{
        commit, load, Body, Commit, Declared, Durability, EdgeDecl, Edit, Note, Repository, Store,
        Value as Property,
    },
    Id, Pin,
};
use knotrail_cli::{checked, hex, Result, CAP};
use knotrail_old::{ordered2 as before, snapshot::Snapshot};
use serde_json::{json, Value};
use std::{fs, io::ErrorKind, path::Path};

const BRANCH: &str = "main";

/// Notes of this kind say which commit an ordered1 revision became. The content
/// is the 32 bytes of the old root and then the 32 bytes of the commit.
const CONVERTED: &str = "converted.ordered1";

pub const EXISTS: &str = "the new repository must not exist yet";
const UNFINISHED: &str = "the new repository could not be completed. The disk can be full, \
    or another program has the unfinished file open";

/// Publish every revision up to a head as a commit in a new repository. It
/// appears under its name once it is complete, so an interrupted conversion can
/// simply be run again.
pub fn carry_over(old: &Old, head: Option<Pin>, to: &str) -> Result<Value> {
    let head = head.map_or_else(|| old.head(), Ok)?;
    let roots = old.revisions(head)?;
    let partial = format!("{to}.partial-{}", std::process::id());
    // An empty file is taken for a new repository. Whoever made it may remove it.
    fs::File::create_new(&partial).map_err(|e| match e.kind() {
        ErrorKind::AlreadyExists => format!("{partial} is in the way"),
        _ => e.to_string(),
    })?;
    let carried = carry(old, roots, Path::new(&partial)).and_then(|report| {
        // SQLite moves the log into the file when it is closed, and cannot say
        // if that failed.
        match Path::new(&format!("{partial}-wal")).exists() {
            true => Err(UNFINISHED.into()),
            false => Ok(report),
        }
    });
    // Unlike a rename, a link never replaces a file that appeared meanwhile.
    let carried = carried.and_then(|report| match fs::hard_link(&partial, to) {
        Ok(()) => Ok(report),
        Err(e) if e.kind() == ErrorKind::AlreadyExists => Err(EXISTS.into()),
        Err(e) => Err(e.to_string()),
    });
    for suffix in ["", "-wal", "-shm"] {
        // What is left over is harmless, and usually there is nothing.
        _ = fs::remove_file(format!("{partial}{suffix}"));
    }
    carried
}
/// A value of the version that wrote the file, as this version has it.
fn value(value: before::Value<'_>) -> Property<'_> {
    match value {
        before::Value::Bool(v) => Property::Bool(v),
        before::Value::Int(v) => Property::Int(v),
        before::Value::Uint(v) => Property::Uint(v),
        before::Value::Float(v) => Property::Float(v),
        before::Value::Text(v) => Property::Text(v),
        before::Value::Bytes(v) => Property::Bytes(v),
        before::Value::Resource(pin, len) => Property::Resource(pin, len),
    }
}
fn body(record: before::Record<'_>) -> Result<Body> {
    let properties: Vec<_> = record
        .properties()
        .map(|(name, v)| (name, value(v)))
        .collect();
    checked(Body::new(record.label, record.origin, &properties))
}
/// A row, with the bits of each weight so that no two zeros are taken for one.
fn row(graph: &before::Graph<'_>, id: Id) -> Result<Vec<(EdgeDecl, u64)>> {
    let declare = |u: &before::Outgoing<'_>| {
        let declared = EdgeDecl {
            id: u.id,
            target: u.target,
            port: u.port,
            weight: u.weight,
            body: body(u.record)?,
        };
        Ok((declared, u.weight.to_bits()))
    };
    checked(graph.row(id))?.uses().iter().map(declare).collect()
}
fn declared(row: Vec<(EdgeDecl, u64)>) -> Vec<EdgeDecl> {
    row.into_iter().map(|(declared, _)| declared).collect()
}
/// Make the commit of the version that wrote the file again with this one, from
/// the graph before it and the graph that it gave: the first one whole, and
/// each later one with what it changed, in the order of the IDs.
fn again(
    store: &Store<'_>,
    earlier: Option<&before::Graph<'_>>,
    graph: &before::Graph<'_>,
    root: Pin,
) -> Result<Commit> {
    let nodes = checked(graph.nodes())?;
    let Some(earlier) = earlier else {
        let whole = |node: &before::Occurrence<'_>| -> Result<Declared> {
            Ok((node.id, body(node.record)?, declared(row(graph, node.id)?)))
        };
        let rows = nodes.iter().map(whole).collect::<Result<Vec<_>>>()?;
        return checked(load(store, root, rows.into_iter().map(Ok)));
    };
    let mut edits = vec![];
    let mut old = checked(earlier.nodes())?.into_iter().peekable();
    let gone = |id| [Edit::SetRow(id, vec![]), Edit::RemoveNode(id)];
    for node in nodes {
        while let Some(removed) = old.next_if(|old| old.id < node.id) {
            edits.extend(gone(removed.id));
        }
        let same = old.next_if(|old| old.id == node.id);
        if same.is_none_or(|old| old.record != node.record) {
            edits.push(Edit::PutNode(node.id, body(node.record)?));
        }
        let was = match same {
            Some(_) => row(earlier, node.id)?,
            None => vec![],
        };
        let now = row(graph, node.id)?;
        if was != now {
            edits.push(Edit::SetRow(node.id, declared(now)));
        }
    }
    edits.extend(old.flat_map(|old| gone(old.id)));
    checked(commit(store, &[earlier.commit()], &edits))
}
/// The version that wrote the file reads each revision, makes its commit and
/// turns that back into a snapshot, which must give the same bytes. This
/// version then makes the commit again, which must be the same commit.
fn carry(old: &Old, roots: Vec<Pin>, to: &Path) -> Result<Value> {
    let mut repository = checked(Repository::create(to, Durability::Device))?;
    let (mut read, mut migration) = (before::Store::new(), before::Migration::new());
    let (mut store, mut last) = (Store::new(), None);
    let (mut before, mut after) = (0, 0);
    let mut carried = vec![];
    for root in roots {
        let bytes = old.read(root)?;
        let source = checked(Snapshot::open(&bytes, root, CAP))?;
        let parent = source.parent();
        let made = checked(migration.next(&read, source))?;
        let made = checked(made.admit(&mut read))?;
        let graph = checked(before::Graph::open(&read, made))?;
        if checked(before::export(&graph, parent, CAP))? != bytes {
            return Err(format!("revision {} does not come back", hex(root)));
        }
        let earlier = last.map(|pin| checked(before::Graph::open(&read, pin)));
        let commit = again(&store, earlier.transpose()?.as_ref(), &graph, root)?;
        if commit.pin() != made {
            return Err(format!(
                "revision {} is another commit in this version",
                hex(root)
            ));
        }
        last = Some(made);
        before += bytes.len();
        after += commit.segment().bytes().len();
        checked(commit.clone().admit(&mut store))?;
        let became = Note {
            kind: CONVERTED.into(),
            data: [root, commit.pin()].concat(),
        };
        checked(repository.publish(BRANCH, &commit, &[became]))?;
        let mut became = json!({"root": hex(root), "commit": hex(commit.pin())});
        // A snapshot alone can name one before it. The commit cannot, and that
        // root is needed to get the same bytes back.
        if carried.is_empty() && parent != Pin::default() {
            became["parent_left_out"] = json!(hex(parent));
        }
        carried.push(became);
    }
    Ok(json!({
        "branch": BRANCH,
        "revisions": carried,
        "bytes_before": before,
        "bytes": after,
    }))
}
