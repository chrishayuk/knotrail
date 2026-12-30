//! Commands that publish.
use crate::live::Bits;
use crate::repository::{id, present, Opened};
use crate::{
    answer::{number, summary, unreadable},
    checked, hex, Result,
};
use knotrail::{
    compute::Sessions,
    ordered2::{
        commit, Body, Commit, Durability, EdgeDecl, Edit, Graph, Repository, Store,
        Value as Property,
    },
    Id,
};
use serde_json::{json, Value};
use std::{path::Path, sync::Arc};

/// The branch of a new repository.
pub const MAIN: &str = "main";
const FEEDS: &str = "FEEDS";
const VALUE: &str = "value";

/// What somebody has to say who drops results.
pub const COPIED: &str = "--i-have-a-copy";

/// Drop every saved result of a repository. Somebody has to say that there is a copy, since
/// those of an operation that is gone cannot be computed again.
pub fn forget_results(file: &str, is_copied: bool) -> Result<Value> {
    let path = Path::new(file);
    // This refuses whatever is no repository, and writes nothing.
    let was_suspect = checked(Repository::has_suspect_results(path))?;
    if !is_copied {
        return Err(format!(
            "nothing was changed. This drops every saved result in {file}, for all sessions. \
             Observations, logs, graphs and checkpoints stay, and results are computed again. \
             **Those of an operation that is gone are lost.** So copy the file and its packs \
             first. Then run: knotrail forget-results {file} {COPIED}"
        ));
    }
    let mut repository = checked(Repository::open(path, Durability::Device))?;
    let sessions = Sessions::of(&mut repository, Bits, 0);
    let sessions = Arc::new(checked(sessions)?);
    let bytes = checked(sessions.held(&repository))?;
    checked(sessions.forget_results(&mut repository))?;
    Ok(json!({"file": file, "dropped_bytes": bytes, "were_suspect": was_suspect}))
}
/// The grid of the guides as a first commit. Uses have IDs in the order of their
/// owners and slots, from one.
pub fn grid(store: &Store<'_>) -> Result<Commit> {
    let wiring: &[(&str, i64, &[Id])] = &[
        ("Generator", 120, &[4, 4, 5]),
        ("Generator", 80, &[5]),
        ("Battery", 45, &[4, 5]),
        ("Switch", 60, &[6, 7]),
        ("Switch", 50, &[7, 8]),
        ("Relay", 40, &[9, 10]),
        ("Relay", 35, &[10, 11]),
        ("Relay", 30, &[11, 12]),
        ("Meter", 18, &[]),
        ("Meter", 22, &[]),
        ("Meter", 12, &[]),
        ("Meter", 9, &[]),
    ];
    let (mut edits, mut last) = (vec![], 0);
    for (owner, (label, value, targets)) in (1..).zip(wiring) {
        let value = [(VALUE, Property::Int(*value))];
        edits.push(Edit::PutNode(
            owner,
            checked(Body::new(label, owner, &value))?,
        ));
        let mut row = vec![];
        for (slot, target) in targets.iter().enumerate() {
            last += 1;
            row.push(EdgeDecl {
                id: last,
                target: *target,
                port: slot as u32,
                weight: if slot % 2 == 0 { 1.0 } else { 0.5 },
                body: checked(Body::new(FEEDS, owner, &[]))?,
            });
        }
        edits.push(Edit::SetRow(owner, row));
    }
    checked(commit(store, &[], &edits))
}
/// A repository where nothing is yet. The library also takes a file that is
/// empty, and that may be somebody's.
pub fn create(file: &Path) -> Result<Repository> {
    if file.symlink_metadata().is_ok() {
        return Err(format!("{} is there already", file.display()));
    }
    let made = Repository::create(file, Durability::Device);
    made.map_err(|e| format!("{} cannot be made: {e}", file.display()))
}
/// The grid in a new repository.
pub fn demo(file: &str) -> Result<Value> {
    let mut store = Store::new();
    let first = grid(&store)?;
    let mut repository = create(Path::new(file))?;
    checked(repository.publish(MAIN, &first, &[]))?;
    let first = checked(first.admit(&mut store))?;
    published(&checked(Graph::open(&store, first))?, MAIN)
}
/// One use that gets another target.
pub struct Repoint<'a> {
    pub source: &'a str,
    pub slot: &'a str,
    pub target: &'a str,
}
impl Repoint<'_> {
    /// Publish it as a commit after another one, on a branch that ends there or
    /// on a new one.
    pub fn publish(&self, file: &str, at: &str, branch: &str) -> Result<Value> {
        // Such a branch would hide the commit of that name.
        let is_commit = branch.len() == 64 && branch.bytes().all(|b| b.is_ascii_hexdigit());
        if branch.trim().is_empty() || is_commit {
            return Err(format!("a branch cannot be called {branch:?}"));
        }
        let opened = Opened::read(file)?;
        let graph = opened.at(at)?;
        let parent = graph.commit();
        let tip = opened.tip(branch);
        if let Some(tip) = tip.filter(|tip| *tip != parent) {
            return Err(format!(
                "branch {branch} is at commit {} and not at {}. Continue from there, or name a new branch",
                hex(tip),
                hex(parent)
            ));
        }
        let made = checked(commit(opened.store(), &[parent], &[self.edit(&graph)?]))?;
        let mut repository = checked(Repository::open(Path::new(file), Durability::Device))?;
        if tip.is_none() {
            checked(repository.branch_at(branch, parent, opened.store()))?;
        }
        checked(repository.publish(branch, &made, &[]))?;
        drop(repository);
        published(&Opened::read(file)?.at(&hex(made.pin()))?, branch)
    }
    /// The same use with the other target.
    pub fn edit(&self, graph: &Graph<'_>) -> Result<Edit> {
        let (source, target) = (id(self.source)?, id(self.target)?);
        let slot: usize = number(self.slot, "a slot")?;
        present(graph, source)?;
        present(graph, target)?;
        let row = graph.row(source).map_err(unreadable(graph.commit()))?;
        let Some(edge) = row.uses().get(slot) else {
            let uses = row.uses().len();
            return Err(format!(
                "occurrence {source} has {uses} uses, so there is no slot {slot}"
            ));
        };
        if edge.target == target {
            return Err(format!(
                "nothing would change, because slot {slot} of {source} already leads to {target}"
            ));
        }
        Ok(Edit::ReplaceEdge(EdgeDecl {
            id: edge.id,
            target,
            port: edge.port,
            weight: edge.weight,
            body: edge.record.into(),
        }))
    }
}
fn published(graph: &Graph<'_>, branch: &str) -> Result<Value> {
    let mut found = summary(graph)?;
    found["branch"] = json!(branch);
    Ok(found)
}
