//! Carries a journal of complete snapshots over to `ordered2` commits.
use knotrail::{
    journal::Journal,
    ordered2::{export, Durability, Graph, Migration, Repository, Store},
    snapshot::Snapshot,
    Pin,
};
use knotrail_cli::{checked, hex, Result, CAP};
use serde_json::{json, Value};
use std::{fs, io::ErrorKind, path::Path};

const BRANCH: &str = "main";

const EXISTS: &str = "the new repository must not exist yet";

/// Publish every revision up to a head as a commit in a new repository. It
/// appears under its name once it is complete, so an interrupted migration can
/// simply be run again.
pub fn migrate(journal: &Journal, head: Pin, to: &str) -> Result<Value> {
    let roots = revisions(journal, head)?;
    if Path::new(to).exists() {
        return Err(EXISTS.into());
    }
    let partial = format!("{to}.partial-{}", std::process::id());
    if Path::new(&partial).exists() {
        return Err(format!("{partial} is in the way"));
    }
    let carried = carry(journal, roots, Path::new(&partial));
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
/// Each revision is turned back into a snapshot before it is published, and
/// must give the same bytes.
fn carry(journal: &Journal, roots: Vec<Pin>, to: &Path) -> Result<Value> {
    let mut repository = checked(Repository::create(to, Durability::Device))?;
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
        checked(repository.publish(BRANCH, &commit, &[]))?;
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
