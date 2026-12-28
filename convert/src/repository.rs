//! Repositories that v0.4 to v0.8 wrote. Their tables are read here, since the
//! engine no longer does. Commits and objects are the same as today.
use crate::copy::{beside, Copy};
use knotrail::{
    ordered2::{Graph, Note, Repository, Store, Verify},
    pin, Pin,
};
use knotrail_cli::{checked, hex, Result};
use serde_json::{json, Value};
use std::{
    collections::BTreeSet,
    fs,
    path::{Path, PathBuf},
};

const SEGMENTS: &str = "SELECT pin,data FROM ordered2_segment ORDER BY sequence";
const PACKS: &str = "SELECT pin FROM ordered2_pack ORDER BY pin";
const HEADS: &str = "SELECT branch,tip FROM ordered2_head ORDER BY branch";
/// Only from the first note on.
const NOTES: &str = "SELECT kind,pin,data FROM ordered2_note ORDER BY sequence";

/// Kinds of notes that begin like this are the engine's own since v0.9, and no
/// release before wrote one.
const RESERVED: &str = "knotrail.";

/// Every name under which a repository can have been opened, as far as this path
/// tells: the path itself and what each link on the way leads to.
fn names(file: &Path) -> Vec<PathBuf> {
    let mut names = vec![file.to_path_buf()];
    // Somebody opened the file already, so the links end somewhere.
    while let Ok(next) = fs::read_link(&names[names.len() - 1]) {
        let directory = names[names.len() - 1].parent().unwrap_or(Path::new(""));
        names.push(directory.join(next));
    }
    names
}
/// Before v0.7.8 a pack was named after a link to the database, if it was opened
/// through one.
fn pack(names: &[PathBuf], id: Pin) -> Result<(PathBuf, Vec<u8>)> {
    let packs = names
        .iter()
        .map(|name| beside(name, &format!(".{}.pack", hex(id))));
    let packs: Vec<_> = packs.collect();
    let found = packs.iter().rev().find(|pack| pack.exists());
    let pack = found.unwrap_or(&packs[packs.len() - 1]);
    match fs::read(pack) {
        Ok(bytes) => Ok((pack.clone(), bytes)),
        Err(e) => Err(format!(
            "{} cannot be read: {e}. If the repository was written through a link, name that \
             link here",
            pack.display()
        )),
    }
}
/// The commits in a segment, as the description of its bytes says. A segment that
/// is not like that is refused when it is attached.
fn commits(segment: &[u8]) -> Vec<Pin> {
    const HEADER: usize = 32;
    const ENTRY: usize = 48;
    const PIN: usize = size_of::<Pin>();
    const COMMIT: &[u8] = b"KTR2C";
    let number = |bytes: Option<&[u8; 8]>| bytes.map_or(0, |b| u64::from_le_bytes(*b) as usize);
    let count = number(segment.get(8..).and_then(<[u8]>::first_chunk));
    let rest = segment.get(HEADER..).unwrap_or_default();
    let (entries, _) = rest.as_chunks::<ENTRY>();
    let is_commit = |entry: &&[u8; ENTRY]| {
        let body = segment.get(number(entry[PIN..].first_chunk())..);
        body.is_some_and(|body| body.starts_with(COMMIT))
    };
    let commits = entries.iter().take(count).filter(is_commit);
    commits
        .filter_map(|entry| entry.first_chunk().copied())
        .collect()
}
/// A commit and all those before it.
fn history(store: &Store<'_>, tip: Pin) -> Result<BTreeSet<Pin>> {
    let (mut seen, mut todo) = (BTreeSet::new(), vec![tip]);
    while let Some(commit) = todo.pop() {
        if seen.insert(commit) {
            let graph = Graph::open(store, commit).and_then(|graph| graph.parents());
            todo.extend(graph.map_err(|e| format!("commit {}: {e}", hex(commit)))?);
        }
    }
    Ok(seen)
}
/// Make a new repository with the same commits, branches and notes. The old files
/// are only copied and read.
pub fn convert(file: &str, old: &Copy, to: &str) -> Result<Value> {
    let (mut store, mut held) = (Store::new(), BTreeSet::new());
    let mut attach = |bytes: Vec<u8>, id, name| {
        held.extend(commits(&bytes));
        let attached = store.attach(bytes, id, Verify::Now);
        attached.map_err(|e| format!("{name} cannot be used: {e}"))
    };
    for (id, bytes) in old.rows::<(Pin, Vec<u8>)>(SEGMENTS)? {
        attach(bytes, id, format!("segment {}", hex(id)))?;
    }
    let names = names(Path::new(file));
    for (id,) in old.rows(PACKS)? {
        let (path, bytes) = pack(&names, id)?;
        attach(bytes, id, path.display().to_string())?;
    }
    let branches: Vec<(String, Pin)> = old.rows(HEADS)?;
    let notes = notes(old)?;
    let (mut reached, mut said) = (BTreeSet::new(), vec![]);
    for (branch, tip) in &branches {
        let mut history = history(&store, *tip)?;
        said.push(json!({"branch": branch, "commit": hex(*tip), "commits": history.len()}));
        reached.append(&mut history);
    }
    // It is read back before it gets its name, and nothing can fail afterwards.
    checked(Repository::restore(
        Path::new(to),
        &store,
        &branches,
        &notes,
        usize::MAX,
    ))?;
    Ok(json!({
        "branches": said,
        "notes": notes.len(),
        "commits_left_in_old_file": held.difference(&reached).count(),
    }))
}
fn notes(old: &Copy) -> Result<Vec<Note>> {
    let mut notes = vec![];
    if !old.has("ordered2_note")? {
        return Ok(notes);
    }
    for (kind, id, data) in old.rows::<(String, Pin, Vec<u8>)>(NOTES)? {
        if pin(&data) != id {
            return Err(format!("a note of the kind {kind} is damaged"));
        }
        notes.push(Note { kind, data });
    }
    if let Some(Note { kind, .. }) = notes.iter().find(|note| note.kind.starts_with(RESERVED)) {
        let count = notes.iter().filter(|note| note.kind == *kind).count();
        return Err(format!(
            "{count} notes of the kind {kind} are in the way. Kinds that begin with {RESERVED} \
             belong to the engine since v0.9"
        ));
    }
    Ok(notes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use knotrail::ordered2::{commit, Body, Edit};

    /// The entries are in the order of their pins, so a commit can be anywhere.
    #[test]
    fn a_commit_is_found_wherever_its_entry_is() {
        let (mut is_first, mut is_last) = (false, false);
        for node in 1..1000 {
            let edits = [Edit::PutNode(node, Body::new("Op", node, &[]).unwrap())];
            let made = commit(&Store::new(), &[], &edits).unwrap();
            let segment = made.segment().bytes();
            assert_eq!(commits(segment), [made.pin()], "node {node}");
            // A header of 32 bytes, and in it from byte 8 on how many entries of
            // 48 bytes follow.
            let count = usize::from(segment[8]);
            let pin = |entry| &segment[32 + 48 * entry..][..32];
            is_first |= pin(0) == made.pin();
            is_last |= pin(count - 1) == made.pin();
            if is_first && is_last {
                return;
            }
        }
        panic!("no commit was at both ends");
    }
}
