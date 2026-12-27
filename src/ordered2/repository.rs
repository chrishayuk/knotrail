//! Named branch heads over SQLite segments and packed files.
//!
//! Small revisions go into SQLite. Compaction moves everything reachable into
//! one immutable pack file beside the database, which can be memory mapped.
//! SQLite alone decides which files count, so a file that no row names is
//! harmless whatever state it is in.
use super::{
    history::compact_to,
    place::{at, directory, path_of, target, with_suffix, Place},
    segment::{Segment, Verify},
    store::Origin,
    Commit, Failure, Store,
};
use crate::{
    database::{
        connect, has_table, is_empty, log_ahead, plain, sibling, use_log, JOURNAL, LOG_FILE,
    },
    pin, read_only, Error, Pin,
};
use rusqlite::{
    params, Connection, OpenFlags, OptionalExtension, Transaction, TransactionBehavior,
};
use std::{
    collections::BTreeMap,
    fs::{self, File},
    io::{
        self, BufWriter,
        ErrorKind::{NotFound, PermissionDenied},
        Write,
    },
    path::{self, Path, PathBuf},
    process,
    sync::atomic::{AtomicU64, Ordering},
};

const PACK: &str = "pack";
/// Packs still being written.
const PARTIAL: &str = "partial";
const PARTIAL_JOURNAL: &str = "partial-journal";
const TAKEN: &str = "there is something already";
const WRITE_BUFFER: usize = 1 << 20;
/// Every repository has it, also one of an earlier version.
const HEADS: &str = "ordered2_head";

mod sql {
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
    /// All later reads see the database as the first one does.
    pub const ONE_MOMENT: &str = "BEGIN DEFERRED";
    pub const FLUSH_DEVICE: &str = "fullfsync";
    pub const FLUSH_CHECKPOINT: &str = "checkpoint_fullfsync";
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
#[derive(Debug)]
pub struct Repository {
    db: Connection,
    /// With all links followed.
    file: PathBuf,
    /// The path that was given, if it is a link.
    link: Option<PathBuf>,
    place: Place,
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
fn pack_of(file: &Path, pin: Pin) -> PathBuf {
    let stem: String = pin.iter().map(|b| format!("{b:02x}")).collect();
    sibling(file, &format!(".{stem}.{PACK}"))
}
/// Give a file its name when it is complete. `write` gets a new file that
/// nobody else uses and says which name it is to have.
fn write_new<T>(
    beside: &Path,
    give: fn(&Path, &Path) -> io::Result<()>,
    write: impl FnOnce(&Path, File) -> Result<(PathBuf, T), Failure>,
) -> Result<T, Failure> {
    let (partial, file) = unfinished(beside)?;
    let done = write(&partial, file).and_then(|(name, out)| {
        give(&partial, &name)?;
        Ok(out)
    });
    done.inspect_err(|_| {
        // Best effort. A leftover is harmless and is listed as unreferenced.
        let _ = fs::remove_file(&partial);
        let _ = fs::remove_file(sibling(&partial, JOURNAL));
    })
}
/// For a pack, whose name says what is in it.
fn replace(partial: &Path, name: &Path) -> io::Result<()> {
    fs::rename(partial, name)
}
fn unread(e: &io::Error, pack: &Path) -> io::Error {
    at(e.kind(), format!("a pack cannot be read ({e})"), pack)
}
fn no_link(e: &io::Error) -> String {
    format!("a backup takes its name with a hard link, which failed ({e})")
}
/// Find out whether [`take`] can work, before much is written for nothing.
fn has_links(partial: &Path, name: &Path) -> io::Result<()> {
    let (second, _) = unfinished(name)?;
    fs::remove_file(&second)?;
    let linked = fs::hard_link(partial, &second);
    let _ = fs::remove_file(&second);
    match linked {
        Err(e) if e.kind() == io::ErrorKind::StorageFull => Err(e),
        // Both names were made here, so it is the file system that has none.
        Err(e) => Err(at(io::ErrorKind::Unsupported, no_link(&e), name)),
        Ok(()) => Ok(()),
    }
}
/// Give a file its name only if nobody has it. A rename would replace what
/// somebody else put there meanwhile. A second name for the file cannot, and it
/// is there with all its content or not at all.
fn take(partial: &Path, name: &Path) -> io::Result<()> {
    use io::ErrorKind::AlreadyExists;
    fs::hard_link(partial, name).map_err(|e| match e.kind() {
        AlreadyExists => at(AlreadyExists, TAKEN, name),
        kind => at(kind, no_link(&e), name),
    })?;
    // Best effort, since the backup is there. The other name is unreferenced.
    let _ = fs::remove_file(partial);
    Ok(())
}
/// Processes on several machines can have the same number and share a volume,
/// so a name that is taken is left alone.
fn unfinished(file: &Path) -> io::Result<(PathBuf, File)> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    loop {
        let next = NEXT.fetch_add(1, Ordering::Relaxed);
        let partial = sibling(file, &format!(".{}-{next}.{PARTIAL}", process::id()));
        // SQLite would take an old journal for that of the new file.
        if sibling(&partial, JOURNAL).try_exists()? {
            continue;
        }
        match File::create_new(&partial) {
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
            made => return Ok((partial, made?)),
        }
    }
}
fn is_pin(stem: &str) -> bool {
    let is_digit = |b: u8| matches!(b, b'0'..=b'9' | b'a'..=b'f');
    stem.len() == 2 * size_of::<Pin>() && stem.bytes().all(is_digit)
}
/// Versions before 0.8 used only the number of the process.
fn is_unfinished(stem: &str) -> bool {
    let is_number = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    let (process, next) = stem.split_once('-').unwrap_or((stem, "0"));
    is_number(process) && is_number(next)
}
/// Files of a repository, chosen by what is between its name and the extension
/// and by the extension. The name of another one can begin with the same name.
fn files_of(file: &Path, is_wanted: impl Fn(&str, &str) -> bool) -> io::Result<Vec<PathBuf>> {
    let mut prefix = file.file_name().unwrap_or_default().to_os_string();
    prefix.push(".");
    let mut out = vec![];
    for entry in fs::read_dir(directory(file))? {
        let name = entry?.file_name();
        let rest = name.as_encoded_bytes();
        let rest = rest.strip_prefix(prefix.as_encoded_bytes());
        let rest = rest.and_then(|rest| str::from_utf8(rest).ok());
        let parts = rest.and_then(|rest| rest.rsplit_once('.'));
        if parts.is_some_and(|(stem, extension)| is_wanted(stem, extension)) {
            out.push(file.with_file_name(name));
        }
    }
    out.sort();
    Ok(out)
}
/// Whether the packs of a lost database may lie there. The file system decides
/// which spellings are one name. Where it tells nobody what is in a directory,
/// nobody is warned.
fn has_packs(file: &Path) -> io::Result<bool> {
    let entries = match fs::read_dir(directory(file)) {
        Err(e) if [NotFound, PermissionDenied].contains(&e.kind()) => return Ok(false),
        entries => entries?,
    };
    for entry in entries {
        let name = entry?.file_name();
        let name = name.to_string_lossy();
        let Some((rest, PACK)) = name.rsplit_once('.') else {
            continue;
        };
        let stem = rest.rsplit_once('.').map(|(_, stem)| stem);
        let is_ours = |stem| with_suffix(file, &format!(".{stem}.{PACK}")).try_exists();
        if let Some(stem) = stem.filter(|stem| is_pin(stem)) {
            if is_ours(stem)? {
                return Ok(true);
            }
        }
    }
    Ok(false)
}
/// The same for what a link leads to and for the link, since versions before
/// 0.8 named packs after it.
fn is_lost(file: &Path) -> io::Result<bool> {
    let target = target(file);
    Ok(has_packs(&target)? || target != file && has_packs(file)?)
}
fn exists(file: &Path) -> Failure {
    let kind = io::ErrorKind::AlreadyExists;
    at(kind, TAKEN, file).into()
}
/// Refuse a path where nothing is.
fn found(file: &Path) -> Result<(), Failure> {
    if file.try_exists()? {
        return Ok(());
    }
    let what = match is_lost(file)? {
        true => "the database is lost and its packs are there",
        false => "no such file",
    };
    Err(at(io::ErrorKind::NotFound, what, file).into())
}
/// Every sync empties the cache of the device until [`Repository::ready`] says
/// otherwise. So a new file is whole whatever its durability, and a checkpoint is
/// always: it writes over the only copy of what was published long ago.
fn connect_safely(file: &Path, more: OpenFlags) -> rusqlite::Result<Connection> {
    let db = connect(file, more)?;
    for flush in [sql::FLUSH_CHECKPOINT, sql::FLUSH_DEVICE] {
        db.pragma_update(None, flush, true)?;
    }
    Ok(db)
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
    /// Refuses in the same way while packs of that name lie there. They can be
    /// all that is left of a repository whose database was lost.
    ///
    /// If somebody else reads the new file for more than five seconds just then,
    /// this fails as busy, and the repository is there. Open it.
    pub fn create(file: &Path, durability: Durability) -> Result<Self, Failure> {
        if is_lost(file)? {
            let what = "there are packs of a repository with this name";
            return Err(at(io::ErrorKind::AlreadyExists, what, file).into());
        }
        let mut db = connect_safely(file, OpenFlags::SQLITE_OPEN_CREATE)?;
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        if !is_empty(&tx)? {
            return Err(exists(file));
        }
        tx.execute_batch(sql::SCHEMA)?;
        tx.commit()?;
        Self::ready(db, file, durability)
    }
    /// Open a repository that is there. This never creates one, so a mistyped
    /// path is [`io::ErrorKind::NotFound`]. Any other database is
    /// [`io::ErrorKind::Unsupported`] and keeps its content.
    ///
    /// Do not call it while another thread of this process is in
    /// [`Self::look`] at the same file. Writes would be refused.
    pub fn open(file: &Path, durability: Durability) -> Result<Self, Failure> {
        found(file)?;
        let db = connect_safely(file, OpenFlags::empty())?;
        Self::expect(&db, file)?;
        Self::ready(db, file, durability)
    }
    /// Read a repository and leave no trace: no file is created or changed, not
    /// even for a moment. A missing or foreign file is refused as by
    /// [`Self::open`].
    ///
    /// The repository is there only inside `read`, which cannot write to it.
    /// Everything that it reads is of one moment. Take out what you need, such as
    /// pins and a loaded [`Store`]:
    ///
    /// ```
    /// # use knotrail::ordered2::{Failure, Repository, Verify};
    /// # fn tip(file: &std::path::Path) -> Result<(), Failure> {
    /// let (tip, store) = Repository::look(file, |repository| {
    ///     Ok((repository.head("main")?, repository.load(Verify::Now)?))
    /// })?;
    /// # Ok(())
    /// # }
    /// ```
    ///
    /// ```compile_fail,E0596
    /// # use knotrail::ordered2::{Failure, Repository};
    /// # fn write(file: &std::path::Path) -> Result<(), Failure> {
    /// Repository::look(file, |repository| repository.branch("new", "main"))?;
    /// # Ok(())
    /// # }
    /// ```
    ///
    /// **Another process may write meanwhile.** If that can have spoiled what was
    /// read, `read` runs again, so let it do nothing else. After about twenty
    /// times this gives up with [`io::ErrorKind::ResourceBusy`]. After
    /// [`io::ErrorKind::NotFound`] it reads up to three times, whether a pack
    /// was missing or `read` said so for a reason of its own.
    ///
    /// **It has to be able to tell that somebody wrote.** If the repository has
    /// no log at that moment, only the length and times of its file say so. So
    /// this waits until a write must give another time: up to two seconds after
    /// the last write where times are kept in whole seconds, as on FAT, and up
    /// to 20 milliseconds elsewhere. A time to come makes every look wait that
    /// long. What can still deceive it is a clock that goes back, or a time that
    /// somebody sets back where the file system keeps no time of change, as on
    /// FAT and exFAT. Then a head may be missing in the store. A commit that
    /// loads still has its pin.
    ///
    /// **No other thread of this process may open the repository for writing
    /// meanwhile.** SQLite has one index of the log for each file and process.
    /// If looking came first, that index is only for reading, and the writer is
    /// refused until it is opened again. A repository that was open before is
    /// not disturbed, and SQLite notes in that index what is being read.
    ///
    /// **A process that was stopped** can leave files that only a writer can put
    /// in order. This refuses them as [`io::ErrorKind::Interrupted`]. Opening
    /// the repository once with [`Self::open`] repairs them, or with
    /// [`Self::create`] if it was stopped while creating.
    pub fn look<T>(
        file: &Path,
        mut read: impl FnMut(&Self) -> Result<T, Failure>,
    ) -> Result<T, Failure> {
        found(file)?;
        read_only::look(file, |db| {
            db.execute_batch(sql::ONE_MOMENT)?;
            Self::expect(&db, file)?;
            read(&Self::with(db, file)?)
        })
    }
    fn expect(db: &Connection, file: &Path) -> Result<(), Failure> {
        match has_table(db, HEADS)? {
            true => Ok(()),
            false => Err(at(io::ErrorKind::Unsupported, "not a repository", file).into()),
        }
    }
    fn ready(db: Connection, file: &Path, durability: Durability) -> Result<Self, Failure> {
        log_ahead(&db)?;
        db.pragma_update(None, sql::FLUSH_DEVICE, durability == Durability::Device)?;
        Self::with(db, file)
    }
    fn with(db: Connection, file: &Path) -> Result<Self, Failure> {
        let is_link = fs::read_link(file).is_ok();
        Ok(Self {
            place: Place::of(&db)?,
            file: path_of(&db).unwrap_or_else(|| file.to_path_buf()),
            link: is_link.then(|| path::absolute(file)).transpose()?,
            db,
        })
    }
    fn write(&mut self) -> Result<Transaction<'_>, Failure> {
        self.place.check()?;
        let mode = TransactionBehavior::Immediate;
        Ok(self.db.transaction_with_behavior(mode)?)
    }
    fn pack(&self, pin: Pin) -> Pack {
        let path = pack_of(&self.file, pin);
        // Versions before 0.8 named packs after the link.
        let old = self.link.as_ref().map(|link| pack_of(link, pin));
        let path = match old {
            Some(old) if old.exists() && !path.exists() => old,
            _ => path,
        };
        Pack { pin, path }
    }
    /// Whether this is lent by [`Self::look`], in a read of its own.
    fn is_looking(&self) -> bool {
        !self.db.is_autocommit()
    }
    /// Read everything into memory under one verification policy.
    pub fn load(&self, verify: Verify) -> Result<Store<'static>, Failure> {
        self.assemble(verify, |store, pack| {
            let bytes = fs::read(&pack.path).map_err(|e| unread(&e, &pack.path))?;
            Ok(store.attach(bytes, pack.pin, verify)?)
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
        let is_looking = self.is_looking();
        let _tx = (!is_looking)
            .then(|| self.db.unchecked_transaction())
            .transpose()?;
        let mut store = Store::new();
        for pin in pins(&self.db, sql::PACKS)? {
            add(&mut store, &self.pack(pin))?;
        }
        let mut stmt = self.db.prepare(sql::SEGMENTS)?;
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
        self.place.check()?;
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
        let origin = store.segment_of(&commit).ok_or(Error::Missing)?;
        let tx = self.write()?;
        if !tx.query_row(sql::HAS_SEGMENT, [origin], |r| r.get(0))? {
            return Err(Error::Missing.into());
        }
        moved(tx.execute(sql::CREATE_HEAD, params![name, commit])?)?;
        tx.commit()?;
        self.place.check()?;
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
        tx.commit()?;
        Ok(self.place.check()?)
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
        self.place.check()?;
        Ok(pin)
    }
    /// Write a complete pack under its final name before any row names it.
    fn install(
        &self,
        fill: impl FnOnce(&mut BufWriter<File>) -> Result<Pin, Failure>,
    ) -> Result<Pack, Failure> {
        let pack = write_new(&self.file, replace, |_, file| {
            let mut out = BufWriter::with_capacity(WRITE_BUFFER, file);
            let pin = fill(&mut out)?;
            let path = pack_of(&self.file, pin);
            let pack = Pack { pin, path };
            out.into_inner()
                .map_err(io::IntoInnerError::into_error)?
                .sync_all()?;
            Ok((pack.path.clone(), pack))
        })?;
        File::open(directory(&self.file))?.sync_all()?;
        Ok(pack)
    }
    /// Pack all history reachable from every branch and drop what it covers.
    ///
    /// Publications may continue meanwhile. They stay in SQLite until the
    /// next compaction. Commit identities do not change. The store must hold
    /// every current head.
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
        // Whatever the durability, since the caller may delete the old packs now.
        File::open(sibling(&self.file, LOG_FILE))?.sync_all()?;
        self.place.check()?;
        Ok(pack)
    }
    /// Copy a consistent snapshot to a new file, with its packs beside it.
    ///
    /// Do not copy the database file alone. Recent commits can still be in
    /// its write-ahead log. Check a backup by loading it with
    /// [`Verify::Now`] and comparing its heads with trusted pins.
    ///
    /// The database gets its name last, so an interrupted backup is no backup
    /// and the same call makes it again. It can leave packs of the new name and
    /// files that end in `.partial` or `.partial-journal`, all of them safe to
    /// delete while there is no database of that name. Refuses a name that is
    /// taken as [`io::ErrorKind::AlreadyExists`], also if somebody takes it
    /// meanwhile.
    ///
    /// The file system must have hard links. FAT and exFAT do not, and there a
    /// backup fails as [`io::ErrorKind::Unsupported`] and leaves nothing. Make it
    /// elsewhere, close it and copy all its files.
    ///
    /// Inside [`Self::look`] this is refused as [`Error::Unsupported`].
    pub fn backup(&self, to: &Path) -> Result<Repository, Failure> {
        if self.is_looking() {
            return Err(Error::Unsupported.into());
        }
        let to = &path::absolute(target(to))?;
        // SQLite would take an old log for that of the new file.
        for taken in ["", LOG_FILE, JOURNAL].map(|suffix| sibling(to, suffix)) {
            if taken.try_exists()? {
                return Err(exists(&taken));
            }
        }
        write_new(to, take, |partial, mut file| {
            has_links(partial, to)?;
            let name = plain(partial);
            let name = name.to_str().ok_or(io::ErrorKind::InvalidFilename)?;
            self.db.execute(sql::COPY, [name])?;
            for pin in pins(&connect(partial, OpenFlags::empty())?, sql::PACKS)? {
                write_new(to, replace, |partial, file| {
                    let from = self.pack(pin).path;
                    fs::copy(&from, partial).map_err(|e| unread(&e, &from))?;
                    file.sync_all()?;
                    Ok((pack_of(to, pin), ()))
                })?;
            }
            use_log(&mut file)?;
            file.sync_all()?;
            // The packs keep their names before the database gets its own.
            File::open(directory(to))?.sync_all()?;
            Ok((to.to_path_buf(), ()))
        })?;
        // SQLite makes files beside it when it is opened, and those without the
        // database would keep the next backup from its name.
        File::open(directory(to))?.sync_all()?;
        Self::open(to, Durability::Device)
    }
    /// Pack files beside the database that no row names: superseded packs and
    /// leftovers of interrupted work. Delete them only while nobody else is
    /// packing. Existing mappings of a deleted file stay valid on Unix.
    ///
    /// Packs that an earlier version named after a link are not listed, since the
    /// link can have led to another repository.
    pub fn unreferenced(&self) -> Result<Vec<PathBuf>, Failure> {
        let named: Vec<_> = self.packs()?.into_iter().map(|p| p.path).collect();
        let mut out = files_of(&self.file, |stem, extension| match extension {
            PACK => is_pin(stem),
            PARTIAL | PARTIAL_JOURNAL => is_unfinished(stem),
            _ => false,
        })?;
        out.retain(|path| !named.contains(path));
        Ok(out)
    }
}
