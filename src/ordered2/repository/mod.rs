//! Named branch heads over SQLite segments and packed files.
//!
//! Small revisions go into SQLite. Compaction moves everything reachable into
//! one immutable pack file beside the database, which can be memory mapped.
//! SQLite alone decides which files count, so a file that no row names is
//! harmless whatever state it is in.
mod backup;
mod files;
mod publish;
mod sql;

use super::{
    place::{at, path_of, Place},
    segment::Verify,
    Failure, Store,
};
use crate::{
    database::{connect, has_table, is_empty, log_ahead},
    read_only, Pin,
};
use files::{exists, found, is_lost, pack_of, unread};
use rusqlite::{Connection, OpenFlags, OptionalExtension, TransactionBehavior};
use std::{
    fs, io,
    path::{self, Path, PathBuf},
};

/// Every repository has it, also one of an earlier version.
const HEADS: &str = "ordered2_head";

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
        let mut db = connect(file, OpenFlags::SQLITE_OPEN_CREATE)?;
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
        let db = connect(file, OpenFlags::empty())?;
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
        db.pragma_update(None, sql::FLUSH_DEVICE, durability == Durability::Device)?;
        log_ahead(&db)?;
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
}
