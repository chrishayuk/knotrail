//! Repositories that v0.4 to v0.8 wrote. Their tables are read here, since the
//! engine no longer does. Commits and objects are the same as today.
use knotrail::{
    ordered2::{Note, Repository, Store, Verify},
    pin, Pin,
};
use knotrail_cli::{checked, hex, Result};
use rusqlite::{types::FromSql, Connection, OptionalExtension};
use serde_json::{json, Value};
use std::{
    fs,
    path::{Path, PathBuf},
    process,
    time::SystemTime,
};

const SEGMENTS: &str = "SELECT pin,data FROM ordered2_segment ORDER BY sequence";
const PACKS: &str = "SELECT pin FROM ordered2_pack ORDER BY pin";
const HEADS: &str = "SELECT branch,tip FROM ordered2_head ORDER BY branch";
/// Only from the first note on.
const NOTES: &str = "SELECT kind,pin,data FROM ordered2_note ORDER BY sequence";
/// A program could keep both in one file.
const SESSIONS: &str = "SELECT name FROM compute_session ORDER BY name";
/// The database, and what SQLite can keep beside it. The index of the log is made
/// again.
const FILES: [&str; 3] = ["", "-wal", "-journal"];

/// A directory of our own. What a stopped process leaves there is harmless.
struct Scratch(PathBuf);
impl Drop for Scratch {
    fn drop(&mut self) {
        _ = fs::remove_dir_all(&self.0);
    }
}
fn beside(file: &Path, suffix: &str) -> PathBuf {
    let mut name = file.as_os_str().to_os_string();
    name.push(suffix);
    name.into()
}
/// Length and time of each file that is there.
fn state(file: &Path) -> Result<Vec<Option<(u64, SystemTime)>>> {
    let of = |suffix| match fs::metadata(beside(file, suffix)) {
        Ok(info) => Ok(Some((info.len(), checked(info.modified())?))),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.to_string()),
    };
    FILES.into_iter().map(of).collect()
}
fn rows<A: FromSql, B: FromSql>(db: &Connection, sql: &str) -> Result<Vec<(A, B)>> {
    let mut found = checked(db.prepare(sql))?;
    let found = checked(found.query_map([], |r| Ok((r.get(0)?, r.get(1)?))))?;
    found.map(checked).collect()
}
fn has(db: &Connection, table: &str) -> Result<bool> {
    let sql = "SELECT 1 FROM sqlite_schema WHERE type='table' AND name=?1";
    let found = checked(db.query_row(sql, [table], |_| Ok(())).optional())?;
    Ok(found.is_some())
}
fn texts(db: &Connection, sql: &str) -> Result<Vec<String>> {
    let mut found = checked(db.prepare(sql))?;
    let found = checked(found.query_map([], |r| r.get(0)))?;
    found.map(checked).collect()
}
/// Before 0.8 a pack was named after a link to the database, if it was opened
/// through one.
fn pack(file: &Path, id: Pin) -> Result<Vec<u8>> {
    let rest = format!(".{}.pack", hex(id));
    let real = checked(fs::canonicalize(file))?;
    let names = [beside(&real, &rest), beside(file, &rest)];
    let name = names.iter().find(|name| name.exists()).unwrap_or(&names[0]);
    fs::read(name).map_err(|e| format!("{} cannot be read: {e}", name.display()))
}
/// Make a new repository with the same commits, branches and notes. The old files
/// are only copied and read. No other program may write to them meanwhile.
pub fn convert(file: &str, to: &str) -> Result<Value> {
    let (file, to) = (Path::new(file), Path::new(to));
    if to.exists() {
        return Err("the new repository must not exist yet".into());
    }
    // SQLite changes files beside a database that it only reads.
    let before = state(file)?;
    let scratch = Scratch(beside(to, &format!(".reading-{}", process::id())));
    checked(fs::create_dir(&scratch.0))?;
    let copy = scratch.0.join("old");
    for (suffix, _) in FILES.iter().zip(&before).filter(|(_, info)| info.is_some()) {
        checked(fs::copy(beside(file, suffix), beside(&copy, suffix)))?;
    }
    if state(file)? != before {
        return Err("somebody is writing to the old repository".into());
    }
    let db = checked(Connection::open(&copy))?;
    let mut store = Store::new();
    for (id, bytes) in rows::<Pin, Vec<u8>>(&db, SEGMENTS)? {
        checked(store.attach(bytes, id, Verify::Now))?;
    }
    let mut found = checked(db.prepare(PACKS))?;
    for id in checked(found.query_map([], |r| r.get(0)))? {
        let id = checked(id)?;
        checked(store.attach(pack(file, id)?, id, Verify::Now))?;
    }
    let branches: Vec<(String, Pin)> = rows(&db, HEADS)?;
    let notes = match has(&db, "ordered2_note")? {
        true => notes(&db)?,
        false => vec![],
    };
    let sessions = match has(&db, "compute_session")? {
        true => texts(&db, SESSIONS)?,
        false => vec![],
    };
    let made = checked(Repository::restore(
        to,
        &store,
        &branches,
        &notes,
        usize::MAX,
    ))?;
    let mut said = vec![];
    for (branch, tip) in &branches {
        if checked(made.head(branch))? != Some(*tip) {
            return Err(format!("branch {branch} does not come back"));
        }
        let commits = checked(made.commits(branch))?;
        said.push(json!({"branch": branch, "commit": hex(*tip), "commits": commits}));
    }
    Ok(json!({
        "branches": said,
        "notes": notes.len(),
        "sessions_left_in_old_file": sessions,
    }))
}
fn notes(db: &Connection) -> Result<Vec<Note>> {
    let mut found = checked(db.prepare(NOTES))?;
    let found = found.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)));
    let mut notes = vec![];
    for note in checked(found)? {
        let (kind, id, data): (String, Pin, Vec<u8>) = checked(note)?;
        if pin(&data) != id {
            return Err(format!("a note of the kind {kind} is damaged"));
        }
        notes.push(Note { kind, data });
    }
    Ok(notes)
}
