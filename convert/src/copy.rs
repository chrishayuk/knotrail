//! An old database is copied and only the copy is opened, since SQLite changes
//! files beside a database that it only reads.
use knotrail_cli::{checked, Result};
use rusqlite::{Connection, OptionalExtension, Row};
use std::{
    fs,
    io::ErrorKind,
    path::{self, Path, PathBuf},
    process,
    time::SystemTime,
};

/// The database and its log. SQLite makes the index of the log again, and a file
/// with a journal to undo is refused before.
const FILES: [&str; 2] = ["", "-wal"];

/// Every table that v0.4 to v0.8 made.
const OURS: [&str; 9] = [
    "compute_result",
    "compute_session",
    "compute_size",
    "compute_tick",
    "ordered2_head",
    "ordered2_note",
    "ordered2_pack",
    "ordered2_segment",
    "qgraph_v1",
];
const TABLES: &str = "SELECT name FROM sqlite_schema
    WHERE type IN ('table','view') AND name NOT LIKE 'sqlite^_%' ESCAPE '^' ORDER BY name";
/// A program could keep them in the file of a repository.
const SESSIONS: &str = "SELECT name FROM compute_session ORDER BY name";

/// A directory of our own. What a stopped process leaves there is harmless.
struct Scratch(PathBuf);
impl Drop for Scratch {
    fn drop(&mut self) {
        _ = fs::remove_dir_all(&self.0);
    }
}
/// Its files are gone when this is dropped.
pub struct Copy {
    db: Connection,
    _scratch: Scratch,
}
impl Copy {
    /// Copy an old database into a directory beside the new repository. No other
    /// program may write to it meanwhile.
    pub fn of(file: &str, to: &str) -> Result<Self> {
        // SQLite keeps the log beside the file that a link leads to.
        let real = checked(fs::canonicalize(file))?;
        let before = state(&real)?;
        if links(&real)? > 1 {
            return Err(format!(
                "{file} has several names (hard links), and its newest commits can lie beside \
                 another one. Open and close it once with the release that wrote it, under the \
                 name that was always used. Then copy it with its packs and convert the copy"
            ));
        }
        // Not relative, since SQLite takes a name that begins with file: for a URI.
        let to = checked(path::absolute(to))?;
        let scratch = beside(&to, &format!(".reading-{}", process::id()));
        // Only what was made here is removed again. A converter on another machine can
        // have the same number.
        checked(fs::create_dir(&scratch))?;
        let scratch = Scratch(scratch);
        let copy = scratch.0.join("old");
        for (suffix, _) in FILES.iter().zip(&before).filter(|(_, info)| info.is_some()) {
            checked(fs::copy(beside(&real, suffix), beside(&copy, suffix)))?;
        }
        if state(&real)? != before {
            return Err(format!("somebody is writing to {file}"));
        }
        Ok(Self {
            db: checked(Connection::open(&copy))?,
            _scratch: scratch,
        })
    }
    /// Every row that a query finds, as a tuple.
    pub fn rows<T>(&self, sql: &str) -> Result<Vec<T>>
    where
        T: for<'a> TryFrom<&'a Row<'a>, Error = rusqlite::Error>,
    {
        let mut found = checked(self.db.prepare(sql))?;
        let found = checked(found.query_map([], |row| T::try_from(row)))?;
        found.map(checked).collect()
    }
    fn names(&self, sql: &str) -> Result<Vec<String>> {
        let names = self.rows::<(String,)>(sql)?;
        Ok(names.into_iter().map(|(name,)| name).collect())
    }
    pub fn has(&self, table: &str) -> Result<bool> {
        let sql = "SELECT 1 FROM sqlite_schema WHERE type='table' AND name=?1";
        let found = checked(self.db.query_row(sql, [table], |_| Ok(())).optional())?;
        Ok(found.is_some())
    }
    /// The names of saved sessions.
    pub fn sessions(&self) -> Result<Vec<String>> {
        match self.has("compute_session")? {
            true => self.names(SESSIONS),
            false => Ok(vec![]),
        }
    }
    /// Tables and views that no version of Knotrail made.
    pub fn foreign(&self) -> Result<Vec<String>> {
        let mut tables = self.names(TABLES)?;
        tables.retain(|name| !OURS.contains(&name.as_str()));
        Ok(tables)
    }
}
/// A log that is no longer than its header has nothing in it.
const LOG_HEADER: u64 = 32;
/// Whether a stopped process left a log here without its index. Only a writer can
/// put that in order.
pub fn lacks_index(file: &str) -> bool {
    let Ok(real) = fs::canonicalize(file) else {
        return false;
    };
    let has_log = fs::metadata(beside(&real, "-wal")).is_ok_and(|log| log.len() > LOG_HEADER);
    has_log && !beside(&real, "-shm").exists()
}
pub fn stopped(file: &str) -> String {
    format!(
        "a process was stopped while it wrote to {file}. Open the file once with the release \
         that wrote it, which repairs it, and then convert it"
    )
}
pub fn beside(file: &Path, suffix: &str) -> PathBuf {
    let mut name = file.as_os_str().to_os_string();
    name.push(suffix);
    name.into()
}
/// Length and time of each file that is there.
fn state(real: &Path) -> Result<Vec<Option<(u64, SystemTime)>>> {
    let of = |suffix| match fs::metadata(beside(real, suffix)) {
        Ok(info) => Ok(Some((info.len(), checked(info.modified())?))),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.to_string()),
    };
    FILES.into_iter().map(of).collect()
}
/// How many names a file has.
#[cfg(unix)]
fn links(real: &Path) -> Result<u64> {
    use std::os::unix::fs::MetadataExt;
    Ok(checked(fs::metadata(real))?.nlink())
}
#[cfg(not(unix))]
fn links(_: &Path) -> Result<u64> {
    Ok(1)
}
