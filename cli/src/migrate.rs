//! Carries a journal of complete snapshots over to `ordered2` commits.
use knotrail::{
    journal::Journal,
    ordered2::{export, Graph, Migration, Repository, Store},
    snapshot::{Pin, Snapshot},
};
use knotrail_cli::{checked, hex, Result, CAP};
use serde_json::{json, Value};
use std::path::Path;

const BRANCH: &str = "main";

/// Publish every revision up to a head as a commit in a new repository. Each
/// one is turned back into a snapshot first, and must give the same bytes.
pub fn migrate(journal: &Journal, head: Pin, to: &str) -> Result<Value> {
    let roots = revisions(journal, head)?;
    let to = Path::new(to);
    if to.exists() {
        return Err("the new repository must not exist yet".into());
    }
    let mut repository = checked(Repository::open(to))?;
    let (mut store, mut migration) = (Store::new(), Migration::new());
    let (mut before, mut after) = (0, 0);
    let mut carried = vec![];
    for root in roots {
        let bytes = checked(journal.read(root))?;
        let source = checked(Snapshot::open(&bytes, root, CAP))?;
        let parent = source.parent();
        let commit = checked(migration.next(&store, source))?;
        before += bytes.len();
        after += commit.segment().bytes().len();
        checked(commit.clone().admit(&mut store))?;
        let graph = checked(Graph::open(&store, commit.pin()))?;
        if checked(export(&graph, parent, CAP))? != bytes {
            return Err(format!("revision {} does not come back", hex(root)));
        }
        checked(repository.publish(BRANCH, &commit))?;
        carried.push(json!({"root": hex(root), "commit": hex(commit.pin())}));
    }
    Ok(json!({
        "branch": BRANCH,
        "revisions": carried,
        "journal_bytes": before,
        "commit_bytes": after,
    }))
}
/// Roots from the first revision to a head.
fn revisions(journal: &Journal, head: Pin) -> Result<Vec<Pin>> {
    let mut roots = vec![head];
    loop {
        let root = roots[roots.len() - 1];
        let bytes = checked(journal.read(root))?;
        match checked(Snapshot::open(&bytes, root, CAP))?.parent() {
            parent if parent == Pin::default() => break,
            parent => roots.push(parent),
        }
    }
    roots.reverse();
    Ok(roots)
}
