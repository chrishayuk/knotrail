//! Optional SQLite reference journal for the experimental snapshot profile.
//! Acknowledges one immutable publication and the new head atomically. The
//! caller owns its trusted head pin and keeps the storage directory private.
use crate::{
    database::{connect, create, has_table, patiently},
    read_only::{self, Refusal},
    snapshot::Snapshot,
    Error, Pin,
};
use rusqlite::{
    ffi::{SQLITE_BUSY, SQLITE_CANTOPEN, SQLITE_READONLY_ROLLBACK},
    Connection, OpenFlags, OptionalExtension, TransactionBehavior,
};
use std::{
    error, fmt, fs,
    io::ErrorKind,
    path::{self, Path, PathBuf},
};

const TABLE: &str = "qgraph_v1";
const SCHEMA: &str = "CREATE TABLE qgraph_v1(
    revision INTEGER PRIMARY KEY, root BLOB NOT NULL UNIQUE CHECK(length(root)=32),
    data BLOB NOT NULL) STRICT;";
/// Ask the device to empty its cache with each sync, also while a file is created.
/// Otherwise a page can be there and the journal that could restore it not.
const FLUSH_DEVICE: &str = "PRAGMA fullfsync=1;";
/// Not only FULL. A commit removes SQLite's own journal, and if a loss of power
/// brings that name back, the commit is undone. This syncs the directory too.
const FLUSH: &str = "PRAGMA synchronous=EXTRA;";

/// A failed operation never yields a partially decoded view.
#[derive(Debug)]
#[non_exhaustive]
pub enum Failure {
    /// A storage failure. Reopen and check the head before retrying a commit.
    Database(rusqlite::Error),
    /// A missing or invalid snapshot, stale publication or exceeded limit.
    Graph(Error),
}
impl fmt::Display for Failure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Database(e) => write!(f, "the journal's database failed: {e}"),
            Self::Graph(e) => write!(f, "the journal's content was refused: {e}"),
        }
    }
}
impl error::Error for Failure {
    fn source(&self) -> Option<&(dyn error::Error + 'static)> {
        match self {
            Self::Database(e) => e.source(),
            Self::Graph(e) => e.source(),
        }
    }
}
impl From<rusqlite::Error> for Failure {
    fn from(e: rusqlite::Error) -> Self {
        Self::Database(e)
    }
}
impl Refusal for Failure {
    const REPAIR: &'static str = "opening it once with Journal::open repairs it";

    fn refused(kind: ErrorKind, what: &str, file: &Path) -> Self {
        let code = match kind {
            ErrorKind::ResourceBusy => SQLITE_BUSY,
            ErrorKind::Interrupted => SQLITE_READONLY_ROLLBACK,
            _ => SQLITE_CANTOPEN,
        };
        let message = format!("{what}: {}", file.display());
        rusqlite::Error::SqliteFailure(rusqlite::ffi::Error::new(code), Some(message)).into()
    }
    fn database(&self) -> Option<&rusqlite::Error> {
        match self {
            Self::Database(e) => Some(e),
            Self::Graph(_) => None,
        }
    }
    /// A journal has no other files.
    fn is_missing(&self) -> bool {
        false
    }
}
impl From<Error> for Failure {
    fn from(e: Error) -> Self {
        Self::Graph(e)
    }
}

/// Connection to a private journal. All published snapshots are immutable.
/// This reference adapter writes complete snapshots, with no pruning.
pub struct Journal {
    access: Access,
    limit: usize,
}
enum Access {
    Writer(Connection),
    /// Opened anew for every read. A connection that leaves no trace would not
    /// see what others publish later.
    Reader(PathBuf),
}
const ZERO: Pin = [0; 32];
/// On macOS SQLite syncs the directory only as far as the cache of the device, and
/// a commit is final once the name of its journal is gone for good.
fn flush_names(db: &Connection) -> Result<(), Failure> {
    let directory = db.path().map(Path::new).and_then(Path::parent);
    if let Some(directory) = directory.filter(|_| cfg!(target_os = "macos")) {
        let synced = fs::File::open(directory).and_then(|names| names.sync_all());
        synced.map_err(|e| Failure::refused(e.kind(), "it could not be synced", directory))?;
    }
    Ok(())
}
fn head(db: &Connection) -> Result<Pin, Failure> {
    match db
        .query_row(
            "SELECT root FROM qgraph_v1 ORDER BY revision DESC LIMIT 1",
            [],
            |r| r.get(0),
        )
        .optional()?
    {
        None => Ok(ZERO),
        Some(ZERO) => Err(Error::Invalid.into()),
        Some(root) => Ok(root),
    }
}
fn checked<T>(
    db: &Connection,
    root: Pin,
    limit: usize,
    inspect: impl FnOnce(&[u8], Snapshot<'_>) -> T,
) -> Result<T, Failure> {
    if root == ZERO {
        return Err(Error::Invalid.into());
    }
    let mut stmt =
        db.prepare("SELECT CASE WHEN length(data)<=?2 THEN data END FROM qgraph_v1 WHERE root=?1")?;
    let mut rows = stmt.query(rusqlite::params![
        root,
        i64::try_from(limit).unwrap_or(i64::MAX)
    ])?;
    let value = rows.next()?.ok_or(Error::Missing)?.get_ref(0)?;
    if value == rusqlite::types::ValueRef::Null {
        return Err(Error::Limit.into());
    }
    let bytes = value.as_blob().map_err(|_| Error::Invalid)?;
    let view = Snapshot::open(bytes, root, limit)?;
    Ok(inspect(bytes, view))
}
impl Journal {
    /// Create or open a dedicated SQLite file. The cap applies per snapshot.
    ///
    /// A file that holds anything else is refused as [`Error::Unsupported`] and
    /// keeps its content. One that is empty or not there becomes a journal.
    pub fn open(file: &Path, limit: usize) -> Result<Self, Failure> {
        let mut db = connect(file, OpenFlags::SQLITE_OPEN_CREATE)?;
        db.execute_batch(FLUSH_DEVICE)?;
        create(&mut db, SCHEMA)?;
        if !patiently(|| has_table(&db, TABLE))? {
            return Err(Error::Unsupported.into());
        }
        db.execute_batch(FLUSH)?;
        let access = Access::Writer(db);
        Ok(Self { access, limit })
    }
    /// Read an existing journal without creating a database or writing its schema.
    /// Nothing beside it is created or changed either, and publishing is refused
    /// as [`Error::Unsupported`]. An absent or incompatible table fails on the
    /// first read.
    ///
    /// Every call opens the file anew, so it sees what others have published by
    /// then. So two calls can see two heads. No other thread of this process may open the journal for writing
    /// during a call. If a process was stopped while it published, the calls are
    /// refused until the journal is opened once with [`Self::open`].
    pub fn read_only(file: &Path, limit: usize) -> Result<Self, Failure> {
        if !fs::exists(file).unwrap_or(false) {
            return Err(Failure::refused(ErrorKind::NotFound, "no such file", file));
        }
        let file = path::absolute(file).unwrap_or_else(|_| file.to_path_buf());
        let access = Access::Reader(file);
        Ok(Self { access, limit })
    }
    fn with<T>(
        &self,
        mut read: impl FnMut(&Connection) -> Result<T, Failure>,
    ) -> Result<T, Failure> {
        match &self.access {
            Access::Writer(db) => read(db),
            Access::Reader(file) => read_only::look(file, |db| read(&db)),
        }
    }
    /// The visible head. All zeroes means no publications. Discovery alone
    /// does not establish that a backup is current or that history is intact.
    pub fn head(&self) -> Result<Pin, Failure> {
        self.with(head)
    }
    /// Verify a single historical publication. Check parent closure with audit.
    pub fn read(&self, root: Pin) -> Result<Vec<u8>, Failure> {
        self.with(|db| checked(db, root, self.limit, |b, _| b.to_vec()))
    }
    /// Validate, compare the expected head, recheck the immediate parent
    /// and append one complete snapshot in a single writer transaction.
    pub fn publish(&mut self, expected: Pin, bytes: &[u8]) -> Result<Pin, Failure> {
        let Access::Writer(db) = &mut self.access else {
            return Err(Error::Unsupported.into());
        };
        if bytes.len() > self.limit {
            return Err(Error::Limit.into());
        }
        let view = Snapshot::identify(bytes, self.limit)?;
        let root = view.root();
        if view.parent() != expected || root == ZERO {
            return Err(Error::Stale.into());
        }
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        if head(&tx)? != expected {
            return Err(Error::Stale.into());
        }
        if expected != ZERO {
            checked(&tx, expected, self.limit, |_, _| ())?;
        }
        tx.execute(
            "INSERT INTO qgraph_v1(root,data) VALUES (?1,?2)",
            rusqlite::params![root, bytes],
        )?;
        tx.commit()?;
        flush_names(db)?;
        Ok(root)
    }
    /// Recheck the complete linear history at a pinned head. Counts revisions
    /// including genesis. No trust in an earlier successful live read.
    pub fn audit(&mut self, expected: Pin, steps: usize) -> Result<usize, Failure> {
        self.with(|db| audit(db, expected, steps, self.limit))
    }
}
fn audit(db: &Connection, expected: Pin, steps: usize, limit: usize) -> Result<usize, Failure> {
    let tx = db.unchecked_transaction()?;
    if head(&tx)? != expected {
        return Err(Error::Stale.into());
    }
    let mut next = expected;
    let mut n = 0;
    let mut stmt = tx.prepare("SELECT root FROM qgraph_v1 ORDER BY revision DESC")?;
    let mut rows = stmt.query([])?;
    while let Some(row) = rows.next()? {
        if n == steps {
            return Err(Error::Limit.into());
        }
        if next == ZERO || row.get::<_, Pin>(0)? != next {
            return Err(Error::Stale.into());
        }
        next = checked(&tx, next, limit, |_, v| v.parent())?;
        n += 1;
    }
    if next != ZERO {
        return Err(Error::Missing.into());
    }
    Ok(n)
}
