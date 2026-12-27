//! Carries ordered1 revisions over to commits.
use crate::old::Old;
use knotrail::{
    ordered2::{export, Durability, Graph, Migration, Note, Repository, Store},
    snapshot::Snapshot,
    Pin,
};
use knotrail_cli::{checked, hex, Result, CAP};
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
    if Path::new(&partial).exists() {
        return Err(format!("{partial} is in the way"));
    }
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
/// Each revision is turned back into a snapshot before it is published, and
/// must give the same bytes.
fn carry(old: &Old, roots: Vec<Pin>, to: &Path) -> Result<Value> {
    let mut repository = checked(Repository::create(to, Durability::Device))?;
    let (mut store, mut migration) = (Store::new(), Migration::new());
    let (mut before, mut after) = (0, 0);
    let mut carried = vec![];
    for root in roots {
        let bytes = old.read(root)?;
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
