//! Named branch heads over SQLite segments and packed files.
//!
//! Small revisions go into SQLite. Compaction moves everything reachable into
//! one immutable pack file beside the database, which can be memory mapped.
//! SQLite alone decides which files count, so a file that no row names is
//! harmless whatever state it is in.
use super::{
    history::compact_to,
    segment::{Segment, Verify},
    store::Origin,
    Commit, Failure, Store,
};
use crate::{pin, Error, Pin};
use rusqlite::{
    params, Connection, ErrorCode, OpenFlags, OptionalExtension, Transaction, TransactionBehavior,
    MAIN_DB,
};
use std::{
    collections::BTreeMap,
    ffi::OsString,
    fs::{self, File},
    io::{self, BufWriter, Write},
    path::{Path, PathBuf},
    process, thread,
    time::{Duration, Instant},
};

const PACK: &str = "pack";
/// Packs still being written.
const PARTIAL: &str = "partial";
const WRITE_BUFFER: usize = 1 << 20;
/// How long to wait for others who open or create the same file.
const PATIENCE: Duration = Duration::from_secs(5);

mod sql {
    /// The write-ahead log needs one flush per commit instead of several.
    pub const LOG: &str = "PRAGMA journal_mode=WAL; PRAGMA synchronous=FULL;";
    pub const IS_EMPTY: &str = "SELECT NOT EXISTS(SELECT 1 FROM sqlite_schema)";
    pub const HAS_HEADS: &str = "SELECT EXISTS(SELECT 1 FROM sqlite_schema
        WHERE type='table' AND name='ordered2_head')";
    pub const SCHEMA: &str = "CREATE TABLE IF NOT EXISTS ordered2_segment(
          sequence INTEGER PRIMARY KEY,
          pin BLOB NOT NULL UNIQUE CHECK(length(pin)=32),
          data BLOB NOT NULL) STRICT;
        CREATE TABLE IF NOT EXISTS ordered2_pack(
          pin BLOB PRIMARY KEY CHECK(length(pin)=32)) STRICT;
        CREATE TABLE IF NOT EXISTS ordered2_head(
          branch TEXT PRIMARY KEY,
          tip BLOB NOT NULL CHECK(length(tip)=32)) STRICT;";
    pub const NOTE_SCHEMA: &str = "CREATE TABLE IF NOT EXISTS ordered2_note(
          sequence INTEGER PRIMARY KEY,
          kind TEXT NOT NULL,
          pin BLOB NOT NULL CHECK(length(pin)=32),
          data BLOB NOT NULL,
          UNIQUE(kind,pin)) STRICT;";
    pub const HAS_NOTES: &str =
        "SELECT count(*) FROM sqlite_schema WHERE type='table' AND name='ordered2_note'";
    pub const ADD_NOTE: &str =
        "INSERT INTO ordered2_note(kind,pin,data) VALUES(?1,?2,?3) ON CONFLICT DO NOTHING";
    pub const NOTES: &str = "SELECT pin,data FROM ordered2_note WHERE kind=?1 ORDER BY sequence";
    pub const FLUSH_DEVICE: &str = "fullfsync";
    pub const SEGMENTS: &str = "SELECT pin,data FROM ordered2_segment ORDER BY sequence";
    pub const SEGMENT_PINS: &str = "SELECT pin FROM ordered2_segment";
    pub const ADD_SEGMENT: &str =
        "INSERT INTO ordered2_segment(pin,data) VALUES(?1,?2) ON CONFLICT DO NOTHING";
    pub const HAS_SEGMENT: &str = "SELECT EXISTS(SELECT 1 FROM ordered2_segment WHERE pin=?1)
        OR EXISTS(SELECT 1 FROM ordered2_pack WHERE pin=?1)";
    pub const HAS_TIP: &str = "SELECT EXISTS(SELECT 1 FROM ordered2_head WHERE tip=?1)";
    pub const DROP_SEGMENT: &str = "DELETE FROM ordered2_segment WHERE pin=?1";
    pub const PACKS: &str = "SELECT pin FROM ordered2_pack ORDER BY pin";
    pub const ADD_PACK: &str = "INSERT INTO ordered2_pack(pin) VALUES(?1) ON CONFLICT DO NOTHING";
    pub const DROP_PACK: &str = "DELETE FROM ordered2_pack WHERE pin=?1";
    pub const COPY: &str = "VACUUM INTO ?1";
    pub const HEAD: &str = "SELECT tip FROM ordered2_head WHERE branch=?1";
    pub const HEADS: &str = "SELECT branch,tip FROM ordered2_head ORDER BY branch";
    pub const CREATE_HEAD: &str =
        "INSERT INTO ordered2_head(branch,tip) VALUES(?1,?2) ON CONFLICT DO NOTHING";
    pub const MOVE_HEAD: &str = "UPDATE ordered2_head SET tip=?2 WHERE branch=?1 AND tip=?3";
}

/// What an acknowledged publication has reached.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Durability {
    /// The operating system has accepted the writes in order. This survives a
    /// stopped process. On macOS a power loss can still discard them.
    System,
    /// The device was also asked to empty its cache. Slower on macOS and the
    /// same as `System` elsewhere.
    Device,
}
/// Something to remember about commits, such as why one was accepted. It is no
/// part of any graph, and backups and compaction keep it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Note {
    /// Tells notes of different meaning apart.
    pub kind: String,
    /// Content in a form of the caller's choice.
    pub data: Vec<u8>,
}
/// A packed file named by the repository.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pack {
    /// Segment identity.
    pub pin: Pin,
    /// Location beside the database.
    pub path: PathBuf,
}
/// Experimental reference repository in a dedicated private directory.
/// Heads are discovery aids. Keep trusted commit pins elsewhere.
pub struct Repository {
    db: Connection,
    file: PathBuf,
}
fn tip(db: &Connection, branch: &str) -> Result<Option<Pin>, Failure> {
    Ok(db.query_row(sql::HEAD, [branch], |r| r.get(0)).optional()?)
}
fn pins(db: &Connection, query: &str) -> Result<Vec<Pin>, Failure> {
    let mut stmt = db.prepare(query)?;
    let rows = stmt.query_map([], |r| r.get(0))?;
    Ok(rows.collect::<Result<_, _>>()?)
}
/// Older repositories have no notes, and only reading one must not change it.
fn add_notes(tx: &Transaction<'_>, notes: &[Note]) -> rusqlite::Result<()> {
    if notes.is_empty() {
        return Ok(());
    }
    tx.execute_batch(sql::NOTE_SCHEMA)?;
    let mut add = tx.prepare(sql::ADD_NOTE)?;
    for note in notes {
        add.execute(params![note.kind, pin(&note.data), note.data])?;
    }
    Ok(())
}
fn at(kind: io::ErrorKind, file: &Path) -> Failure {
    let what = match kind {
        io::ErrorKind::Unsupported => "not a repository",
        io::ErrorKind::AlreadyExists => "there is something already",
        _ => "no such file",
    };
    io::Error::new(kind, format!("{what}: {}", file.display())).into()
}
/// A path is only ever a path, never a URI.
fn connect(file: &Path, more: OpenFlags) -> rusqlite::Result<Connection> {
    let flags = OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX | more;
    Connection::open_with_flags(file, flags)
}
fn is_busy(error: &rusqlite::Error) -> bool {
    error.sqlite_error_code() == Some(ErrorCode::DatabaseBusy)
}
/// Turning on the write-ahead log needs the file for a moment without anybody
/// else, and SQLite does not wait for that.
fn log_ahead(db: &Connection) -> rusqlite::Result<()> {
    let start = Instant::now();
    loop {
        match db.execute_batch(sql::LOG) {
            Err(e) if is_busy(&e) && start.elapsed() < PATIENCE => {
                thread::sleep(Duration::from_millis(1));
            }
            done => return done,
        }
    }
}
/// A head write that matched no row lost a race or named a taken branch.
fn moved(rows: usize) -> Result<(), Failure> {
    match rows {
        1 => Ok(()),
        _ => Err(Error::Stale.into()),
    }
}
impl Repository {
    /// Create a repository in a new file. Its directory must exist.
    ///
    /// Refuses a file that holds anything as [`io::ErrorKind::AlreadyExists`].
    /// An empty one is taken, since creating may have been interrupted there.
    pub fn create(file: &Path, durability: Durability) -> Result<Self, Failure> {
        let mut db = connect(file, OpenFlags::SQLITE_OPEN_CREATE)?;
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        if !tx.query_row(sql::IS_EMPTY, [], |r| r.get(0))? {
            return Err(at(io::ErrorKind::AlreadyExists, file));
        }
        tx.execute_batch(sql::SCHEMA)?;
        tx.commit()?;
        Self::ready(db, file, durability)
    }
    /// Open a repository that is there. This never creates one, so a mistyped
    /// path is [`io::ErrorKind::NotFound`]. Any other database is
    /// [`io::ErrorKind::Unsupported`] and keeps its content.
    pub fn open(file: &Path, durability: Durability) -> Result<Self, Failure> {
        if !file.try_exists()? {
            return Err(at(io::ErrorKind::NotFound, file));
        }
        let db = connect(file, OpenFlags::empty())?;
        Self::expect(&db, file)?;
        Self::ready(db, file, durability)
    }
    /// Open a repository only to read it. No file is created or changed, not even
    /// for a moment, and everything that would write is refused. A missing or
    /// foreign file is refused as by [`Self::open`].
    ///
    /// Another process may have it open. What that one writes later may be
    /// missed or spoil a read. A commit that was read still matches its pin. If
    /// it is this process that has it open, SQLite shares the index of its log
    /// between both, and notes there what is being read.
    pub fn read_only(file: &Path) -> Result<Self, Failure> {
        if !file.try_exists()? {
            return Err(at(io::ErrorKind::NotFound, file));
        }
        let db = crate::read_only::open(file)?;
        Self::expect(&db, file)?;
        Ok(Self {
            db,
            file: file.to_path_buf(),
        })
    }
    fn expect(db: &Connection, file: &Path) -> Result<(), Failure> {
        match db.query_row(sql::HAS_HEADS, [], |r| r.get(0))? {
            true => Ok(()),
            false => Err(at(io::ErrorKind::Unsupported, file)),
        }
    }
    fn ready(db: Connection, file: &Path, durability: Durability) -> Result<Self, Failure> {
        db.pragma_update(None, sql::FLUSH_DEVICE, durability == Durability::Device)?;
        log_ahead(&db)?;
        Ok(Self {
            db,
            file: file.to_path_buf(),
        })
    }
    fn write(&mut self) -> Result<Transaction<'_>, Failure> {
        let mode = TransactionBehavior::Immediate;
        Ok(self.db.transaction_with_behavior(mode)?)
    }
    fn beside(&self, stem: &str, extension: &str) -> PathBuf {
        let mut name = OsString::from(&self.file);
        name.push(format!(".{stem}.{extension}"));
        name.into()
    }
    fn pack(&self, pin: Pin) -> Pack {
        let stem: String = pin.iter().map(|b| format!("{b:02x}")).collect();
        let path = self.beside(&stem, PACK);
        Pack { pin, path }
    }
    /// Read everything into memory under one verification policy.
    pub fn load(&self, verify: Verify) -> Result<Store<'static>, Failure> {
        self.assemble(verify, |store, pack| {
            Ok(store.attach(fs::read(&pack.path)?, pack.pin, verify)?)
        })
    }
    /// Read packs in place through the caller's mapping. Small segments are
    /// copied and checked now. Pack contents are checked when first used.
    ///
    /// A concurrent compaction can retire a pack before it is opened. Retry
    /// if the file is missing.
    pub fn load_mapped<B>(
        &self,
        map: impl Fn(PathBuf) -> io::Result<B>,
    ) -> Result<Store<'static>, Failure>
    where
        B: AsRef<[u8]> + Send + Sync + 'static,
    {
        self.assemble(Verify::Now, |store, pack| {
            Ok(store.mount_from(Some(pack.pin), map(pack.path.clone())?)?)
        })
    }
    fn assemble(
        &self,
        verify: Verify,
        mut add: impl FnMut(&mut Store<'static>, &Pack) -> Result<(), Failure>,
    ) -> Result<Store<'static>, Failure> {
        // One read transaction sees either side of a compaction, never both.
        let tx = self.db.unchecked_transaction()?;
        let mut store = Store::new();
        for pin in pins(&tx, sql::PACKS)? {
            add(&mut store, &self.pack(pin))?;
        }
        let mut stmt = tx.prepare(sql::SEGMENTS)?;
        let mut rows = stmt.query([])?;
        while let Some(row) = rows.next()? {
            store.attach(row.get::<_, Vec<u8>>(1)?, row.get(0)?, verify)?;
        }
        Ok(store)
    }
    /// Packed files in use.
    pub fn packs(&self) -> Result<Vec<Pack>, Failure> {
        let pins = pins(&self.db, sql::PACKS)?;
        Ok(pins.into_iter().map(|pin| self.pack(pin)).collect())
    }
    /// Current tip of a branch.
    pub fn head(&self, branch: &str) -> Result<Option<Pin>, Failure> {
        tip(&self.db, branch)
    }
    /// Branch names and tips in name order.
    pub fn branches(&self) -> Result<Vec<(String, Pin)>, Failure> {
        let mut stmt = self.db.prepare(sql::HEADS)?;
        let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
        Ok(rows.collect::<Result<_, _>>()?)
    }
    /// Start a branch at the current tip of another one.
    pub fn branch(&mut self, name: &str, from: &str) -> Result<Pin, Failure> {
        let tx = self.write()?;
        let start = tip(&tx, from)?.ok_or(Error::Missing)?;
        moved(tx.execute(sql::CREATE_HEAD, params![name, start])?)?;
        tx.commit()?;
        Ok(start)
    }
    /// Start a branch at any commit that was published here, however long ago.
    /// Editing the past goes this way, since a branch only moves forward.
    ///
    /// The store tells where the commit is kept. A commit that is only in the
    /// store, such as a trial, is refused as missing. So is one that a
    /// compaction moved since the store was loaded. Load it again then.
    pub fn branch_at(
        &mut self,
        name: &str,
        commit: Pin,
        store: &Store<'_>,
    ) -> Result<Pin, Failure> {
        // The identity of something else in the store is no commit.
        crate::ordered2::Graph::open(store, commit)?;
        let origin = store.origin(&commit).flatten().ok_or(Error::Missing)?;
        let tx = self.write()?;
        if !tx.query_row(sql::HAS_SEGMENT, [origin], |r| r.get(0))? {
            return Err(Error::Missing.into());
        }
        moved(tx.execute(sql::CREATE_HEAD, params![name, commit])?)?;
        tx.commit()?;
        Ok(commit)
    }
    /// Append a commit's segment and advance the branch from the commit's
    /// first parent, or create it for a parentless commit. Both or neither.
    ///
    /// Whatever the commit shares with something that was never published here,
    /// such as a trial in the same store, is written as well. A merge is refused
    /// as missing a parent unless its other parents are published. If they are,
    /// but a compaction came since, load the store and merge again.
    ///
    /// Notes about the commit are kept with it. The store in memory does not
    /// change. To read the commit there, follow this with [`Commit::admit`].
    pub fn publish(
        &mut self,
        branch: &str,
        commit: &Commit,
        notes: &[Note],
    ) -> Result<Pin, Failure> {
        let segment = commit.segment();
        let lacking = self.lacking(commit)?;
        self.advance(branch, commit, |tx| {
            add_notes(tx, notes)?;
            for segment in lacking.iter().chain([segment]) {
                tx.execute(sql::ADD_SEGMENT, params![segment.pin(), segment.bytes()])?;
            }
            Ok(())
        })
    }
    /// What a commit needs beyond its segment and its first parent, and nobody
    /// published here. Refuses a merge with a parent that is not published.
    ///
    /// Later writes cannot make the answer wrong. A branch only moves forward and
    /// is never removed, so whatever was published stays reachable, and
    /// compaction drops a segment only into a pack that has all of it. If
    /// branches could be removed, this would have to run inside the write.
    fn lacking(&self, commit: &Commit) -> Result<Option<Segment>, Failure> {
        let has = |query: &str, pin: &Pin| -> Result<bool, Failure> {
            Ok(self.db.query_row(query, [pin], |r| r.get(0))?)
        };
        let mut known: BTreeMap<Origin, bool> = BTreeMap::new();
        let mut is_here = |origin: Origin| -> Result<bool, Failure> {
            if let Some(is_here) = known.get(&origin) {
                return Ok(*is_here);
            }
            let found = match origin {
                Some(pin) => has(sql::HAS_SEGMENT, &pin)?,
                None => false,
            };
            known.insert(origin, found);
            Ok(found)
        };
        for (parent, origin) in commit.others() {
            if !is_here(*origin)? && !has(sql::HAS_TIP, parent)? {
                return Err(Error::Missing.into());
            }
        }
        let mut lacking = vec![];
        for shared in commit.shared() {
            if !is_here(shared.origin)? {
                lacking.push((shared.pin, shared.bytes.clone()));
            }
        }
        Ok((!lacking.is_empty()).then(|| Segment::seal(lacking)))
    }
    /// Keep notes without publishing a commit. An equal note is kept once.
    pub fn add_notes(&mut self, notes: &[Note]) -> Result<(), Failure> {
        let tx = self.write()?;
        add_notes(&tx, notes)?;
        Ok(tx.commit()?)
    }
    /// The content of all notes of one kind, oldest first. A damaged one is an
    /// error.
    pub fn notes(&self, kind: &str) -> Result<Vec<Vec<u8>>, Failure> {
        let mut notes = vec![];
        if self
            .db
            .query_row(sql::HAS_NOTES, [], |r| r.get::<_, i64>(0))?
            == 0
        {
            return Ok(notes);
        }
        let mut stmt = self.db.prepare(sql::NOTES)?;
        for row in stmt.query_map([kind], |r| Ok((r.get(0)?, r.get(1)?)))? {
            let (expected, data): (Pin, Vec<u8>) = row?;
            if pin(&data) != expected {
                return Err(Error::Invalid.into());
            }
            notes.push(data);
        }
        Ok(notes)
    }
    /// Like [`Repository::publish`], with the segment written straight to a pack
    /// file. Use it for a first import, or whenever a segment is many
    /// megabytes, which SQLite would write twice.
    pub fn publish_packed(
        &mut self,
        branch: &str,
        commit: &Commit,
        notes: &[Note],
    ) -> Result<Pin, Failure> {
        let lacking = self.lacking(commit)?;
        let segments = lacking.iter().chain([commit.segment()]);
        let packs = segments.map(|segment| {
            self.install(|out| {
                out.write_all(segment.bytes())?;
                Ok(segment.pin())
            })
        });
        let packs = packs.collect::<Result<Vec<_>, _>>()?;
        self.advance(branch, commit, |tx| {
            add_notes(tx, notes)?;
            for pack in &packs {
                tx.execute(sql::ADD_PACK, [pack.pin])?;
            }
            Ok(())
        })
    }
    fn advance(
        &mut self,
        branch: &str,
        commit: &Commit,
        add: impl FnOnce(&Transaction<'_>) -> rusqlite::Result<()>,
    ) -> Result<Pin, Failure> {
        let pin = commit.pin();
        let tx = self.write()?;
        add(&tx)?;
        moved(match commit.parents().first() {
            Some(parent) => tx.execute(sql::MOVE_HEAD, params![branch, pin, parent])?,
            None => tx.execute(sql::CREATE_HEAD, params![branch, pin])?,
        })?;
        tx.commit()?;
        Ok(pin)
    }
    /// Write a complete pack under its final name before any row names it.
    fn install(
        &self,
        fill: impl FnOnce(&mut BufWriter<File>) -> Result<Pin, Failure>,
    ) -> Result<Pack, Failure> {
        if self.db.is_readonly(MAIN_DB)? {
            return Err(Error::Unsupported.into());
        }
        let partial = self.beside(&process::id().to_string(), PARTIAL);
        let mut out = BufWriter::with_capacity(WRITE_BUFFER, File::create(&partial)?);
        let filled = fill(&mut out).inspect_err(|_| {
            // Best effort. A leftover is harmless and is listed as unreferenced.
            let _ = fs::remove_file(&partial);
        });
        let pack = self.pack(filled?);
        out.into_inner()
            .map_err(io::IntoInnerError::into_error)?
            .sync_all()?;
        fs::rename(&partial, &pack.path)?;
        File::open(self.directory())?.sync_all()?;
        Ok(pack)
    }
    fn directory(&self) -> &Path {
        match self.file.parent() {
            Some(parent) if parent != Path::new("") => parent,
            _ => Path::new("."),
        }
    }
    /// Pack all history reachable from every branch and drop what it covers.
    ///
    /// Publications may continue meanwhile. They stay in SQLite until the
    /// next compaction. Commit identities do not change. Run one compaction
    /// per process at a time. The store must hold every current head.
    ///
    /// The database file does not shrink. SQLite uses the space again.
    pub fn compact(&mut self, store: &Store<'_>, limit: usize) -> Result<Pack, Failure> {
        let (segments, packs, tips) = {
            let tx = self.db.unchecked_transaction()?;
            let mut stmt = tx.prepare(sql::HEADS)?;
            let tips = stmt
                .query_map([], |r| r.get(1))?
                .collect::<Result<Vec<Pin>, _>>()?;
            (pins(&tx, sql::SEGMENT_PINS)?, pins(&tx, sql::PACKS)?, tips)
        };
        let pack = self.install(|out| compact_to(store, &tips, limit, out))?;
        let tx = self.write()?;
        // Drop only what was listed above, never something published since.
        for (query, covered) in [(sql::DROP_SEGMENT, segments), (sql::DROP_PACK, packs)] {
            for pin in covered {
                tx.execute(query, [pin])?;
            }
        }
        tx.execute(sql::ADD_PACK, [pack.pin])?;
        tx.commit()?;
        Ok(pack)
    }
    /// Copy a consistent snapshot to a new file, with its packs beside it.
    ///
    /// Do not copy the database file alone. Recent commits can still be in
    /// its write-ahead log. Check a backup by loading it with
    /// [`Verify::Now`] and comparing its heads with trusted pins.
    pub fn backup(&self, to: &Path) -> Result<Repository, Failure> {
        let name = to.to_str().ok_or(io::ErrorKind::InvalidFilename)?;
        self.db.execute(sql::COPY, [name])?;
        let copy = Self::open(to, Durability::Device)?;
        for pack in copy.packs()? {
            fs::copy(self.pack(pack.pin).path, &pack.path)?;
            File::open(&pack.path)?.sync_all()?;
        }
        File::open(copy.directory())?.sync_all()?;
        Ok(copy)
    }
    /// Pack files beside the database that no row names: superseded packs and
    /// leftovers of interrupted work. Delete them only while nobody else is
    /// packing. Existing mappings of a deleted file stay valid on Unix.
    pub fn unreferenced(&self) -> Result<Vec<PathBuf>, Failure> {
        let named: Vec<_> = self.packs()?.into_iter().map(|p| p.path).collect();
        let mut prefix = self.file.file_name().unwrap_or_default().to_os_string();
        prefix.push(".");
        let mut out = vec![];
        for entry in fs::read_dir(self.directory())? {
            let path = self.file.with_file_name(entry?.file_name());
            let ours = path.file_name().is_some_and(|name| {
                name.as_encoded_bytes()
                    .starts_with(prefix.as_encoded_bytes())
            });
            let packed = path.extension().is_some_and(|e| e == PACK || e == PARTIAL);
            if ours && packed && !named.contains(&path) {
                out.push(path);
            }
        }
        out.sort();
        Ok(out)
    }
}
