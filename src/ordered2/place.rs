//! Which files a database consists of, and whether they are still those that
//! were opened.
use super::Failure;
use rusqlite::{Connection, ErrorCode, MAIN_DB};
use std::{
    ffi::OsString,
    fs::{self, File, Metadata},
    io::{self, ErrorKind},
    path::{Path, PathBuf},
    thread,
    time::{Duration, Instant},
};

/// How long to wait for others who open the same file.
const PATIENCE: Duration = Duration::from_secs(5);

/// Tells files apart that had the same path one after the other.
#[cfg(unix)]
type FileId = (u64, u64);
/// Only a missing file is noticed.
#[cfg(not(unix))]
type FileId = ();

#[cfg(unix)]
fn id_of(found: &Metadata) -> FileId {
    use std::os::unix::fs::MetadataExt;
    (found.dev(), found.ino())
}
#[cfg(not(unix))]
fn id_of(_: &Metadata) -> FileId {}

/// What a path led to when the database was opened.
#[derive(Debug)]
enum Opened {
    /// Never opened here, since closing it would take the locks of SQLite away.
    Known(FileId),
    /// FAT and exFAT number a file by where it begins, so an empty one gets
    /// another number when something is written. An open file is asked again.
    Held(File),
}
impl Opened {
    fn id(&self) -> io::Result<FileId> {
        match self {
            Self::Known(id) => Ok(*id),
            Self::Held(file) => Ok(id_of(&file.metadata()?)),
        }
    }
}
fn known(path: PathBuf) -> io::Result<(PathBuf, Opened)> {
    let id = id_of(&fs::metadata(&path)?);
    Ok((path, Opened::Known(id)))
}
/// An error that names the file.
pub(crate) fn at(kind: ErrorKind, what: impl std::fmt::Display, file: &Path) -> io::Error {
    io::Error::new(kind, format!("{what}: {}", file.display()))
}
pub(crate) fn directory(file: &Path) -> &Path {
    match file.parent() {
        Some(parent) if parent != Path::new("") => parent,
        _ => Path::new("."),
    }
}
pub(crate) fn with_suffix(file: &Path, suffix: &str) -> PathBuf {
    let mut name = OsString::from(file);
    name.push(suffix);
    name.into()
}
/// More links than this are taken for a circle.
const MOST_LINKS: usize = 40;

/// What a path leads to, also if nothing is there yet.
pub(crate) fn target(file: &Path) -> PathBuf {
    let mut file = file.to_path_buf();
    for _ in 0..MOST_LINKS {
        let Ok(next) = fs::read_link(&file) else {
            break;
        };
        file = directory(&file).join(next);
    }
    file
}
/// The files that SQLite keeps beside a database while it is open. The newest
/// commits can be only in the first. The second says what is in it. SQLite
/// locks the second, and empties the first now and then.
const LOG: &str = "-wal";
const INDEX: &str = "-shm";
/// Reads the database too, which makes SQLite open the log. From then on it stays
/// the same file until the last connection is closed.
const HAS_LOG: &str = "SELECT journal_mode='wal' AND (SELECT count(*) FROM sqlite_schema)>=0
    FROM pragma_journal_mode";

/// Do this again while others are in the way. SQLite needs the file for a moment
/// without anybody else to open the log, and does not wait for that.
fn patiently<T>(mut step: impl FnMut() -> rusqlite::Result<T>) -> rusqlite::Result<T> {
    let start = Instant::now();
    loop {
        match step() {
            Err(e)
                if e.sqlite_error_code() == Some(ErrorCode::DatabaseBusy)
                    && start.elapsed() < PATIENCE =>
            {
                thread::sleep(Duration::from_millis(1));
            }
            done => return done,
        }
    }
}
/// The files of an open database. None of them for one in memory.
#[derive(Debug)]
pub(crate) struct Place(Vec<(PathBuf, Opened)>);
impl Place {
    /// Ask this after the log was turned on.
    pub fn of(db: &Connection) -> Result<Self, Failure> {
        let Some(path) = path_of(db) else {
            return Ok(Self(vec![]));
        };
        let [log, index] = [LOG, INDEX].map(|suffix| with_suffix(&path, suffix));
        let mut files = vec![known(path)?];
        // Whoever only reads needs no log and reports no write as done.
        if !db.is_readonly(MAIN_DB)? && patiently(|| db.query_row(HAS_LOG, [], |r| r.get(0)))? {
            let held = File::open(&log)?;
            files.extend([(log, Opened::Held(held)), known(index)?]);
        }
        Ok(Self(files))
    }
    /// SQLite goes on writing to files that were removed or replaced, where
    /// nobody finds it. So ask this before a write, and again before it is
    /// reported as done.
    pub fn check(&self) -> io::Result<()> {
        for (path, opened) in &self.0 {
            let found = fs::metadata(path).map(|found| id_of(&found));
            let what = match found {
                Ok(id) if id == opened.id()? => continue,
                Ok(_) => "it was replaced since the database was opened",
                Err(e) if e.kind() == ErrorKind::NotFound => "it is no longer there",
                Err(e) => return Err(e),
            };
            return Err(at(ErrorKind::NotFound, what, path));
        }
        Ok(())
    }
}
/// The full path that SQLite uses, with all links followed. A later change of
/// directory is no matter for it.
pub(crate) fn path_of(db: &Connection) -> Option<PathBuf> {
    db.path().filter(|path| !path.is_empty()).map(PathBuf::from)
}
