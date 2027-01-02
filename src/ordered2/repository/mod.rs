//! Named branch heads over SQLite segments and packed files.
//!
//! Small revisions go into SQLite, and are joined there as they become many.
//! Compaction moves everything reachable into one immutable pack file beside the
//! database, which can be memory mapped. SQLite alone decides which files count,
//! so a file that no row names is harmless whatever state it is in.
//!
//! | Module | What it does |
//! |---|---|
//! | `meta` | Format, lineage, copy, state and features |
//! | `seal` | What the tables that name things have to hold |
//! | `heads`, `notes`, `sessions` | Branches, notes about commits, and the names of saved sessions |
//! | `files` | Names of the files beside the database |
//! | `segments` | Finds and reads one object |
//! | `levels` | Adds segments and joins them |
//! | `shelf` | Lends the segments to a store |
//! | `publish` | Branches, commits, notes and compaction |
//! | `backup` | Copies, and files that nobody needs |
mod backup;
#[cfg(feature = "dense")]
mod changes;
#[cfg(feature = "dense")]
mod dense;
#[cfg(feature = "dense")]
mod derived;
mod files;
#[cfg(feature = "compute")]
mod frames;
pub(crate) mod heads;
#[cfg(feature = "dense")]
mod import;
mod levels;
mod meta;
mod notes;
#[cfg(feature = "compute")]
mod owners;
#[cfg(feature = "compute")]
pub(crate) mod pages;
mod publish;
mod recover;
#[cfg(feature = "compute")]
mod rescued;
mod restore;
pub(crate) mod seal;
#[cfg(feature = "compute")]
pub(crate) mod seen;
mod segments;
pub(crate) mod sessions;
mod shelf;
pub(crate) mod soundness;
mod sql;
mod turn;

use super::{
    history::ancestry,
    outside::Outside,
    place::{at, path_of, target, Place},
    segment::Verify,
    Failure, Store,
};
use crate::{
    database::{is_busy, is_empty, log_ahead},
    read_only, Pin,
};
#[cfg(feature = "dense")]
pub use dense::DamagedBlock;
use files::{connect_safely, exists, found, is_lost, unread, Files};
pub use meta::Recognised;
pub use recover::{Recovered, UnfitCheckpoint};
use rusqlite::{Connection, OpenFlags, TransactionBehavior};
use segments::{check_order, packs, Listing};
use shelf::Shelf;
use std::{
    cell::OnceCell,
    fs, io,
    path::{Path, PathBuf},
};
use turn::Turn;
#[cfg(feature = "compute")]
use {rusqlite::Transaction, std::cell::Cell};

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
    /// Length of the file in bytes.
    pub length: u64,
    /// Number of objects in it.
    pub objects: u64,
}
/// A repository in a dedicated private directory. Its format is experimental.
/// Heads are discovery aids. Keep trusted commit pins elsewhere.
#[derive(Debug)]
pub struct Repository {
    db: Connection,
    files: Files,
    lineage: Pin,
    place: Place,
    /// How much memory the uses of a whole graph may take while they are sorted.
    #[cfg(feature = "dense")]
    sorts_within: usize,
    /// The damage that a check of the whole file found and nobody can repair. From then
    /// on nothing is written here. It is not kept in the file.
    broken: OnceCell<String>,
    /// What such a check left open for writes, as of this version of the file. Nothing was
    /// written here since. So nobody checks it again who only tries the same again.
    #[cfg(feature = "compute")]
    checked: Cell<Option<i64>>,
    #[cfg(feature = "compute")]
    seen: seen::Seen,
}
/// Give a store every segment of the database, the oldest first, and every pack that rests on
/// others.
fn add_segments(
    db: &Connection,
    files: &Files,
    store: &mut Store<'_>,
    verify: Verify,
) -> Result<(), Failure> {
    #[cfg(feature = "dense")]
    if changes::are_there(db)? {
        return changes::add_to(db, files, store, verify);
    }
    let mut listing = Listing::read(db, files, Listing::default(), |_| false)?;
    for held in listing.0.iter_mut().rev() {
        store.attach(held.whole(db)?, held.pin, verify)?;
    }
    Ok(())
}
/// Let everything here be of one moment. Inside a look or a transaction it is.
fn at_once<T>(
    db: &Connection,
    read: impl FnOnce(&Connection) -> Result<T, Failure>,
) -> Result<T, Failure> {
    let _tx = (db.is_autocommit())
        .then(|| db.unchecked_transaction())
        .transpose()?;
    read(db)
}
/// Find out what a file is before anything opens it for writing, which can already
/// change it: a log that a stopped process left goes into the database, and the
/// files beside it go away. Only a repository of a format and with features that
/// this version knows is left to that.
fn judged(file: &Path, judge: impl Fn(&Connection) -> Result<(), Failure>) -> Result<(), Failure> {
    let is_ours = meta::is_ours(file);
    let real = target(file);
    // With nothing beside it, opening puts nothing in order, and who opens it reads
    // and refuses. With no log the database says it alone, and only a refusal has to
    // be sure.
    if is_ours
        && (read_only::is_single(&real)?
            || !read_only::has_log(&real)? && read_only::alone(file, |db| judge(db).ok()).is_some())
    {
        return Ok(());
    }
    match read_only::look_whatever(file, |db| judge(&db)) {
        Err(e) if is_ours && is_unsure(&e) && meta::may_repair(file) => Ok(()),
        Err(e) if is_stopped(&e) => Err(stranger(file)),
        judged => judged,
    }
}
fn is_stopped(failure: &Failure) -> bool {
    matches!(failure, Failure::Io(e) if e.kind() == io::ErrorKind::Interrupted)
}
/// Whether a file could not be judged because of its state, or of others who use it.
fn is_unsure(failure: &Failure) -> bool {
    match failure {
        Failure::Database(e) => is_busy(e) || read_only::is_passing(e),
        Failure::Io(e) => e.kind() == io::ErrorKind::ResourceBusy || is_stopped(failure),
        _ => false,
    }
}
fn stranger(file: &Path) -> Failure {
    let what = match read_only::never_was(file) {
        true => {
            "a process was stopped here while it created the file. Create it again with the \
                program that was at it. If that is refused too, delete the file and its \
                journal: nothing was ever complete in them"
        }
        false => {
            "a process was stopped here, and it is no repository that this version can \
                repair. Open it once with the program that wrote it"
        }
    };
    at(io::ErrorKind::Interrupted, what, file).into()
}
/// Why a file could not be read. The advice to open it is only good for a repository that
/// this version opens, so any other is refused as [`Repository::open`] refuses it.
fn advised(file: &Path, failure: Failure) -> Failure {
    if !is_stopped(&failure) {
        return failure;
    }
    let _turn = Turn::at(file);
    let judged = judged(file, |db| meta::understood(db, file));
    judged.err().unwrap_or(failure)
}
/// Refuse a name under which something is that creating would destroy.
fn unused(file: &Path) -> Result<(), Failure> {
    let taken = |what| Err(at(io::ErrorKind::AlreadyExists, what, file).into());
    if is_lost(file)? {
        return taken("there are packs of a repository with this name");
    }
    if file.try_exists()? {
        let judged = judged(file, |db| match is_empty(db)? {
            true => Ok(()),
            false => Err(exists(file)),
        });
        return match judged {
            // Creating a repository was begun.
            Err(e) if is_stopped(&e) && read_only::never_was(file) && meta::is_begun(file)? => {
                Ok(())
            }
            judged => judged,
        };
    }
    // SQLite would remove either. After a loss of power the name of a file that was being
    // created can be lost, and that of its journal not. Nothing is in that one.
    let real = target(file);
    match read_only::has_log(&real)? || read_only::has_pages(&real)? {
        true => taken("there is the log or journal of a database with this name"),
        false => Ok(()),
    }
}
impl Repository {
    /// Create a repository in a new file. Its directory must exist.
    ///
    /// Refuses a file that holds anything as [`io::ErrorKind::AlreadyExists`].
    /// An empty one is taken, since creating may have been interrupted there.
    /// Refuses in the same way while packs, a log or a journal of that name lie
    /// there. They can be all that is left of a database that was lost.
    ///
    /// If somebody else reads the new file for more than five seconds just then,
    /// this fails as busy, and the repository is there. Open it.
    pub fn create(file: &Path, durability: Durability) -> Result<Self, Failure> {
        let _turn = Turn::at(file);
        unused(file)?;
        let mut db = connect_safely(file, OpenFlags::SQLITE_OPEN_CREATE)?;
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        if !is_empty(&tx)? {
            return Err(exists(file));
        }
        meta::begin(&tx)?;
        tx.commit()?;
        Self::ready(db, file, durability)
    }
    /// Open a repository that is there. This never creates one, so a mistyped
    /// path is [`io::ErrorKind::NotFound`]. Any other database is
    /// [`io::ErrorKind::Unsupported`]. So is a repository
    /// that a version before 0.9 wrote, one of a later format, and one with a
    /// feature that this version has to know to read it. The message says which.
    /// **All of these stay as they are, with what lies beside them.** They are known
    /// before anything opens them for writing. If another process puts a file in the
    /// place of one that was just judged, that does not hold.
    ///
    /// One that was never finished is [`io::ErrorKind::Interrupted`], and so is a file
    /// of another program that was stopped while it wrote.
    ///
    /// Every pack must be there with its length. If the database is there and
    /// empty beside packs of its name, it is refused as lost.
    ///
    /// A feature that this version has to know to write is refused by each write
    /// and not here.
    ///
    /// Threads that open the same file do it one after the other. If another process
    /// holds it, each of them waits its five seconds before it fails as busy, so the
    /// last one waits for all of them.
    ///
    /// Do not call it while another thread of this process is in
    /// [`Self::look`] at the same file. Writes would be refused.
    pub fn open(file: &Path, durability: Durability) -> Result<Self, Failure> {
        found(file)?;
        let _turn = Turn::at(file);
        judged(file, |db| meta::understood(db, file))?;
        let db = connect_safely(file, OpenFlags::empty())?;
        at_once(&db, |db| meta::read(db, file, PathBuf::new()))?;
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
    /// read, `read` runs again, so let it do nothing else and hand on every error:
    /// it can be one of that moment, also [`Failure::Damaged`]. After about twenty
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
        let looked = read_only::look(file, |db| {
            db.execute_batch(sql::ONE_MOMENT)?;
            read(&Self::with(db, file)?)
        });
        looked.map_err(|e| advised(file, e))
    }
    fn ready(db: Connection, file: &Path, durability: Durability) -> Result<Self, Failure> {
        log_ahead(&db)?;
        db.pragma_update(None, sql::FLUSH_DEVICE, durability == Durability::Device)?;
        Self::with(db, file)
    }
    fn with(db: Connection, file: &Path) -> Result<Self, Failure> {
        let real = path_of(&db).unwrap_or_else(|| file.to_path_buf());
        let place = Place::of(&db)?;
        let (lineage, files) = at_once(&db, |db| {
            let (lineage, files) = meta::read(db, file, real)?;
            packs(db, &files)?.iter().try_for_each(Pack::check)?;
            Ok((lineage, files))
        })?;
        Ok(Self {
            db,
            files,
            lineage,
            place,
            #[cfg(feature = "dense")]
            sorts_within: import::SORTS_WITHIN,
            broken: OnceCell::new(),
            #[cfg(feature = "compute")]
            checked: Cell::new(None),
            #[cfg(feature = "compute")]
            seen: seen::Seen::default(),
        })
    }
    /// What a SQLite database is, before anything else about it is asked. This
    /// leaves no trace, also if a stopped process left a log beside it. A file that
    /// is no database is an error.
    pub fn recognise(file: &Path) -> Result<Recognised, Failure> {
        found(file)?;
        if meta::is_ours(file) {
            return Ok(Recognised::Repository);
        }
        let _turn = Turn::at(file);
        match read_only::look_whatever(file, |db| Ok(meta::recognise(&db)?)) {
            Err(e) if is_stopped(&e) => Err(stranger(file)),
            recognised => recognised,
        }
    }
    /// 32 random bytes from when the repository was created. Its backups have
    /// the same.
    pub fn lineage(&self) -> Pin {
        self.lineage
    }
    /// 32 random bytes that only this copy has. A backup gets its own. A copy
    /// made with the file system cannot be told from its original.
    pub fn copy(&self) -> Pin {
        self.files.copy
    }
    /// Read at one moment, after comparing what the repository says about itself.
    fn sealed<T>(
        &self,
        read: impl FnOnce(&Connection) -> Result<T, Failure>,
    ) -> Result<T, Failure> {
        at_once(&self.db, |db| {
            seal::check(db)?;
            read(db)
        })
    }
    /// Refuse every write from now on.
    pub(crate) fn give_up(&self, damage: &str) {
        self.broken.get_or_init(|| damage.into());
    }
    /// Something saved is not whole. If the file itself is broken too, and nobody can repair
    /// that, refuse every write from now on. `check` says what is wrong in the whole file,
    /// and whether it can be repaired. It is asked once until something is written.
    #[cfg(feature = "compute")]
    pub(crate) fn check_once(
        &self,
        check: impl FnOnce(&Transaction<'_>) -> Result<Option<(String, bool)>, Failure>,
    ) {
        // Read before the check, so a write in between only asks for another one.
        let version = self.db.query_row(sql::VERSION, [], |r| r.get(0)).ok();
        if version.is_some() && self.checked.get() == version {
            return;
        }
        match self.read(check) {
            Ok(Some((said, false))) => self.give_up(&said),
            Ok(_) => self.checked.set(version),
            // Nobody knows. The next one asks again.
            Err(_) => {}
        }
    }
    /// The shared results as the last save left them, if nobody else has written until now.
    /// None says nothing about them.
    #[cfg(feature = "compute")]
    pub(crate) fn established(&self) -> Option<seen::Established> {
        let results = self.seen.results()?;
        let version = self.db.query_row(sql::VERSION, [], |r| r.get(0)).ok();
        (version.is_some() && version == self.seen.version()).then_some(results)
    }
    /// Whether [`Self::check_once`] would not ask.
    #[cfg(all(test, feature = "compute"))]
    pub(crate) fn is_checked(&self) -> bool {
        self.checked.get().is_some()
    }
    fn is_writable(&self) -> Result<(), Failure> {
        let damage = self.broken.get().cloned();
        damage.map_or(Ok(()), |damage| Err(Failure::File(damage)))
    }
    /// Whether a save can go on from the last one without reading everything.
    #[cfg(all(test, feature = "compute"))]
    pub(crate) fn has_map(&self) -> bool {
        self.seen.has_map()
    }
    /// Let the commit of the next save fail.
    #[cfg(all(test, feature = "compute"))]
    pub(crate) fn refuse_next_save(&mut self) {
        self.seen.is_refusing = true;
    }
    /// How many writes looked at their pages since the last question, and how many of them
    /// asked for a check of the whole file.
    #[cfg(all(test, feature = "compute"))]
    pub(crate) fn looked(&self) -> [u32; 2] {
        self.seen.looked.take()
    }
    /// Let the next save not know which pages it wrote.
    #[cfg(all(test, feature = "compute"))]
    pub(crate) fn doubt_next_save(&mut self) {
        self.seen.is_unsure = true;
    }
    /// Damage a row so that nothing here notices that anybody wrote.
    #[cfg(all(test, feature = "compute"))]
    pub(crate) fn hurt_unseen(&mut self, sql: &str, with: impl rusqlite::Params) {
        let seen = std::mem::take(&mut self.seen);
        assert_eq!(self.db.execute(sql, with).unwrap(), 1, "{sql}");
        self.seen = seen;
        self.seen.pass_over(&self.db, self.place.log().unwrap());
    }
    /// Whether this is lent by [`Self::look`], in a read of its own.
    fn is_looking(&self) -> bool {
        !self.db.is_autocommit()
    }
    /// Whether a second connection can read the same.
    fn can_lend(&self) -> bool {
        !self.is_looking() && path_of(&self.db).is_some()
    }
    /// Read everything into memory and check it, or read it when it is used.
    ///
    /// With [`Verify::Now`] the store has all of it, and needs the files no
    /// more. That takes the time and memory of the whole history.
    ///
    /// With [`Verify::OnRead`] this reads a line for each segment. An object is
    /// read and checked when somebody first asks for it, and stays in memory
    /// from then on. The store keeps the database open for that, and sees what
    /// the repository holds by then: also what was published later, and no
    /// longer what a compaction dropped. If the files cannot be read,
    /// its answer is [`Error::Unread`](crate::Error::Unread). Inside
    /// [`Self::look`], and for a database in memory, all of it is read at once.
    pub fn load(&self, verify: Verify) -> Result<Store<'static>, Failure> {
        let mut store = Store::new();
        if verify == Verify::OnRead && self.can_lend() {
            self.lend(&mut store, &[])?;
            return Ok(store);
        }
        self.copy_to(&mut store, verify, |store, pack| {
            let bytes = fs::read(&pack.path).map_err(|e| unread(&e, &pack.path))?;
            pack.attach_to(store, bytes, verify)
        })?;
        Ok(store)
    }
    /// Read packs in place through the caller's mapping, and the segments in
    /// the database as [`Self::load`] does with [`Verify::OnRead`]. Everything
    /// is checked when it is first used.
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
        let mut store = Store::new();
        let mount = |store: &mut Store<'static>, pack: &Pack| {
            #[cfg(feature = "dense")]
            if pack.form()? != dense::Form::Usual {
                let bytes = fs::read(&pack.path).map_err(|e| unread(&e, &pack.path))?;
                return pack.attach_to(store, bytes, Verify::Now);
            }
            let mapped = map(pack.path.clone())?;
            pack.agrees(mapped.as_ref())?;
            Ok(store.mount_as(mapped, pack.pin)?)
        };
        if self.can_lend() {
            // A dense one is read block by block, like what is in the database.
            let mut packs = vec![];
            for pack in self.packs()? {
                #[cfg(feature = "dense")]
                if pack.form()? != dense::Form::Usual {
                    continue;
                }
                packs.push(pack);
            }
            packs.iter().try_for_each(|pack| mount(&mut store, pack))?;
            self.lend(&mut store, &packs)?;
        } else {
            self.copy_to(&mut store, Verify::Now, mount)?;
        }
        Ok(store)
    }
    /// Let a store read what it does not have from these files.
    fn lend(&self, store: &mut Store<'static>, held: &[Pack]) -> Result<(), Failure> {
        self.place.check()?;
        let held = held.iter().map(|pack| pack.pin).collect();
        // A store has no limit until somebody sets one.
        let shelf = Shelf::open(&self.files, held, None)?;
        // It opened the files by their names.
        self.place.check()?;
        store.read_from(Outside::new(shelf));
        #[cfg(feature = "dense")]
        store.leave_out(self.without()?);
        #[cfg(feature = "dense")]
        if self.sealed(dense::is_allowed)? {
            store.keep_changes();
        }
        Ok(())
    }
    /// Bring every segment into memory.
    fn copy_to(
        &self,
        store: &mut Store<'static>,
        verify: Verify,
        mut add: impl FnMut(&mut Store<'static>, &Pack) -> Result<(), Failure>,
    ) -> Result<(), Failure> {
        // One read transaction sees either side of a compaction, never both.
        self.sealed(|db| {
            #[cfg(feature = "dense")]
            store.leave_out(derived::left_out(db)?);
            #[cfg(feature = "dense")]
            if dense::is_allowed(db)? {
                store.keep_changes();
            }
            for pack in packs(db, &self.files)? {
                #[cfg(feature = "dense")]
                match pack.form()? {
                    dense::Form::Usual => {}
                    dense::Form::Dense { has_places } => dense::expect_form(db, has_places)?,
                    // It may need all of the others.
                    dense::Form::Changed { .. } => {
                        changes::expect(db)?;
                        continue;
                    }
                }
                add(store, &pack)?;
            }
            let mut read = || add_segments(db, &self.files, store, verify);
            // If they are out of order, there is a way out, so say that.
            read().or_else(|e| check_order(db).and(Err(e)))
        })
    }
    /// Packed files in use.
    pub fn packs(&self) -> Result<Vec<Pack>, Failure> {
        self.sealed(|db| packs(db, &self.files))
    }
    /// Current tip of a branch. This compares the whole list of branches, so None
    /// says that there is none and never that one was lost. That takes 0.1 ms with 100
    /// branches and 8 ms with 10,000. Whoever asks often calls [`Self::branches`] once.
    /// A damaged list is
    /// [`Failure::Damaged`], here and wherever a branch is asked for.
    pub fn head(&self, branch: &str) -> Result<Option<Pin>, Failure> {
        Ok(self.found(branch)?.map(|(tip, _)| tip))
    }
    fn found(&self, branch: &str) -> Result<Option<(Pin, i64)>, Failure> {
        self.sealed(|db| heads::find(db, branch))
    }
    /// How many commits the tip of a branch reaches, itself included, as the
    /// repository has it written down. [`Self::check_heads`] counts them.
    pub fn commits(&self, branch: &str) -> Result<Option<u64>, Failure> {
        let commits = self
            .found(branch)?
            .map(|(_, commits)| u64::try_from(commits));
        Ok(commits.transpose().map_err(|_| crate::Error::Invalid)?)
    }
    /// Branch names and tips in name order.
    pub fn branches(&self) -> Result<Vec<(String, Pin)>, Failure> {
        let heads = self.sealed(heads::all)?.into_iter();
        Ok(heads.map(|(branch, tip, _)| (branch, tip)).collect())
    }
    /// Count what each branch reaches, and refuse a number that is written down
    /// wrong as [`io::ErrorKind::InvalidData`]. This reads every commit of the
    /// history, but no graph. No history may have more commits than the limit. The
    /// lists of notes and of saved sessions are compared too, and a damaged one is
    /// [`Failure::Damaged`]. So are segments that lie out of order, and parts that are not
    /// exactly theirs, also while every commit still loads.
    ///
    /// Gives a text for each time that this repository, or the one it was copied from, was
    /// made by [`Self::recover`]. That is no damage. The page of the format has its lines.
    pub fn check_heads(&self, store: &Store<'_>, limit: usize) -> Result<Vec<String>, Failure> {
        let (all, recovered) = self.sealed(|db| {
            notes::check(db)?;
            sessions::check(db)?;
            Listing::to_write(db)?.check_parts(db)?;
            Ok((heads::all(db)?, notes::of(db, notes::RECOVERED)?))
        })?;
        for (branch, tip, commits) in all {
            let found = ancestry(store, &[tip], limit)?.len();
            if i64::try_from(found) != Ok(commits) {
                let what = format!("branch {branch} has {found} commits and not {commits}");
                return Err(at(io::ErrorKind::InvalidData, what, &self.files.file).into());
            }
        }
        let text =
            |note| String::from_utf8(note).map_err(|_| Failure::Damaged(super::Damage::Notes));
        recovered.into_iter().map(text).collect()
    }
}
