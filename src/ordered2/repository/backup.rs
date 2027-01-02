//! Copies of a repository, and files that it does not need.
#[cfg(feature = "compute")]
use super::rescued::lacking;
use super::{
    files::{exists, replace, take, unread, Files},
    heads,
    meta::{self, may_write, random},
    notes,
    publish::damage,
    recover::copy_without,
    seal,
    segments::{packs, Listing},
    sessions,
    soundness::{self, is_malformed, Judged, RESULTS},
    sql, Durability, Repository,
};
use crate::{
    database::{connect, plain, sibling, JOURNAL, LOG_FILE},
    ordered2::{
        place::{at, directory, target},
        Failure,
    },
    Error,
};
use rusqlite::{Connection, ErrorCode, OpenFlags};
use std::{
    fs::{self, File},
    io::{self, Seek, SeekFrom, Write},
    path::{self, Path, PathBuf},
};

/// Where the header of a SQLite file has the versions that writing and reading it
/// take, one byte each, and the version with a log.
/// See <https://www.sqlite.org/fileformat.html#file_format_version_numbers>.
const FORMAT_VERSIONS: u64 = 18;
const WITH_LOG: u8 = 2;

/// Refuse a name that is taken. SQLite would take an old log for that of a new
/// file.
pub(super) fn free(file: &Path) -> Result<(), Failure> {
    for taken in ["", LOG_FILE, JOURNAL].map(|suffix| sibling(file, suffix)) {
        if taken.try_exists()? {
            return Err(exists(&taken));
        }
    }
    Ok(())
}
/// Copy every row to an empty file. This reads at one moment and keeps the order in which
/// the rows lie.
pub(super) fn copy_rows(from: &Connection, partial: &Path) -> Result<Connection, Failure> {
    let name = plain(partial);
    let name = name.to_str().ok_or(io::ErrorKind::InvalidFilename)?;
    from.execute(sql::COPY, [name])?;
    let db = connect(partial, OpenFlags::empty())?;
    db.execute_batch(sql::NO_JOURNAL)?;
    Ok(db)
}
/// Give a copy a number of its own and packs of its own. It is unfinished until its state
/// says otherwise.
pub(super) fn give_packs(db: &Connection, from: &Files, files: &Files) -> Result<(), Failure> {
    meta::set_copy(db, &files.copy)?;
    seal::renew(db)?;
    for pack in packs(db, files)? {
        files.write_new(replace, |partial, file| {
            let from = from.pack(&pack.pin);
            let copied = fs::copy(&from, partial).map_err(|e| unread(&e, &from))?;
            if copied != pack.length {
                return Err(at(io::ErrorKind::InvalidData, "a pack was cut", &from).into());
            }
            file.sync_all()?;
            Ok((pack.path.clone(), ()))
        })?;
    }
    Ok(())
}
/// Refuse a repository of which a list, or the parts of the segments, is not what it has
/// to be.
fn check_lists(db: &Connection) -> Result<(), Failure> {
    seal::check(db)?;
    heads::all(db)?;
    notes::check(db)?;
    sessions::check(db)?;
    Listing::to_write(db)?.check_parts(db)?;
    Ok(())
}
/// Make these indexes of a copy again from their tables. SQLite cannot say which of the two
/// was changed. If it was a table, the lists do not fit what they have to hold any more, and
/// then the copy stays as damaged as the original, for everybody to see.
fn index_again(db: &Connection, indexes: &[String]) -> Result<(), Failure> {
    let tx = db.unchecked_transaction()?;
    for index in indexes {
        match tx.execute_batch(&format!("REINDEX main.\"{index}\"")) {
            // Two rows of the table are alike.
            Err(e) if e.sqlite_error_code() == Some(ErrorCode::ConstraintViolation) => {
                return Ok(());
            }
            done => done?,
        }
    }
    match check_lists(&tx).and_then(|()| notes::check_content(&tx)) {
        Ok(()) => Ok(tx.commit()?),
        Err(Failure::Damaged(_)) => Ok(()),
        Err(e) => Err(e),
    }
}
/// Say in the header of a closed database that it has a write-ahead log, as
/// `PRAGMA journal_mode=WAL` does. Opening it for writing would do that later,
/// under its name, and a process that is stopped then leaves a journal to undo.
pub(super) fn use_log(file: &mut File) -> io::Result<()> {
    file.seek(SeekFrom::Start(FORMAT_VERSIONS))?;
    file.write_all(&[WITH_LOG; 2])
}
/// Whether something of the sessions is missing. A program without them cannot tell.
#[cfg(not(feature = "compute"))]
fn lacking(tx: &Connection, _: &crate::Pin) -> Result<Option<String>, Failure> {
    let said = "beside other damage, saved sessions cannot be checked by this program";
    Ok(sessions::are_kept(tx)?.then(|| said.into()))
}
/// What SQLite found in an original that can be copied.
struct Found {
    is_sound: bool,
    /// Those of the evidence that are not right.
    indexes: Vec<String>,
}
impl Repository {
    /// Copy a consistent snapshot to a new file, with its packs beside it.
    ///
    /// Do not copy the database file alone. Recent commits can still be in
    /// its write-ahead log. Check a backup by loading it with
    /// [`Verify::Now`](super::Verify::Now) and comparing its heads with trusted pins.
    ///
    /// The copy has the lineage of this repository and a random number of its
    /// own, which its packs have in their names.
    ///
    /// The database gets its name last, so an interrupted backup is no backup
    /// and the same call makes it again. It can leave packs of the new name and
    /// files that end in `.partial` or `.partial-journal`, all of them safe to
    /// delete while there is no database of that name. A later backup has another
    /// number and does not list them as its own. Refuses a name that is
    /// taken as [`io::ErrorKind::AlreadyExists`], also if somebody takes it
    /// meanwhile.
    ///
    /// The file system must have hard links. FAT and exFAT do not, and there a
    /// backup fails as [`io::ErrorKind::Unsupported`] and leaves nothing. Make it
    /// elsewhere, close it and copy all its files.
    ///
    /// **If anything but results may be damaged, this is refused, and nothing is written.**
    /// SQLite copies a damaged page without a word, and can leave rows out. In the copy
    /// nothing would show that. So it checks the whole original first, as in
    /// [`Self::check_file`]. Lists and segments that are out of order or not whole are
    /// [`Failure::Damaged`]. All else that is found in branches, notes, segments, sessions,
    /// their logs, ticks and checkpoints is [`Failure::File`], and so is a page that is
    /// used twice, and whatever cannot be given to one table. The check is made just before
    /// the copy, and others can write in between.
    ///
    /// Damage in saved results alone takes no backup away. They can be computed again. The
    /// copy has those that can be read, or none, and a session that is opened there does not
    /// take a damaged one. An index that is damaged is made again in the copy, unless the
    /// table was changed and not the index. Then the copy has the same damage, and
    /// [`Self::check_file`] names it there too.
    ///
    /// To keep a damaged file, close it everywhere and copy the file itself, with its log and
    /// its packs. [`Self::recover`] makes a new repository of some of them.
    ///
    /// **This says nothing about damage that SQLite does not see,** and the copy has it too:
    /// rows of a log, of ticks or of checkpoints that are gone or older without a trace in
    /// another page, and bytes that changed in a pack. Of packs only the length is compared.
    /// [`Self::check_heads`], [`Self::check_sessions`] and loading with
    /// [`Verify::Now`](super::Verify::Now) find that, in the original as in the copy.
    ///
    /// A folder for the copy that does not exist is refused as [`io::ErrorKind::NotFound`],
    /// with its path, before anything is checked. Inside [`Self::look`] this is refused as
    /// [`Error::Unsupported`].
    pub fn backup(&self, to: &Path) -> Result<Repository, Failure> {
        if self.is_looking() {
            return Err(Error::Unsupported.into());
        }
        let to = path::absolute(target(to))?;
        // Said before the whole original is checked, which can take long.
        let folder = directory(&to);
        if !folder.is_dir() {
            let what = "there is no such folder for the backup, so make it first";
            return Err(at(io::ErrorKind::NotFound, what, folder).into());
        }
        // Whoever does not know everything may not make another repository of it.
        let found = self.check_original()?;
        free(&to)?;
        let copy = random(&self.db)?;
        let files = Files { file: to, copy };
        let done = files.write_new(take, |partial, mut file| {
            files.has_links(partial)?;
            self.copy_into(partial, &files, &found)?;
            use_log(&mut file)?;
            file.sync_all()?;
            // The packs keep their names before the database gets its own.
            File::open(directory(&files.file))?.sync_all()?;
            Ok((files.file.clone(), ()))
        });
        done.inspect_err(|_| files.remove_all())?;
        // SQLite makes files beside it when it is opened, and those without the
        // database would keep the next backup from its name.
        File::open(directory(&files.file))?.sync_all()?;
        Self::open(&files.file, Durability::Device)
    }
    /// Refuse to copy evidence that SQLite would not copy whole. Comparing the copy with the
    /// original does not show it: a page that hides rows hides them from both. Returns what
    /// is wrong and can be copied nevertheless.
    fn check_original(&self) -> Result<Found, Failure> {
        let tx = self.db.unchecked_transaction()?;
        let refused = seal::check(&tx)
            .and_then(|()| may_write(&tx, &self.files.file))
            .and_then(|()| check_lists(&tx));
        match refused {
            // SQLite says here only that something is malformed.
            Ok(()) | Err(Failure::Database(_)) => {}
            Err(refused) => return Err(refused),
        }
        let lines = soundness::whole(&tx)?;
        let lost = match soundness::judge(&tx, &lines)? {
            Judged::Lost(said) => said,
            Judged::Whole(indexes) => {
                refused?;
                let is_sound = lines.is_empty();
                // An older page of a log can lie beside other damage that hides it.
                let lost = match is_sound {
                    true => None,
                    false => lacking(&tx, &self.lineage)?,
                };
                match lost {
                    Some(said) => said,
                    None => return Ok(Found { is_sound, indexes }),
                }
            }
        };
        let can_repair = damage(&tx)?.is_some_and(|(_, can_repair)| can_repair);
        Err(self.refuse((lost, can_repair)))
    }
    /// Fill an empty file, which is complete only when its packs are there.
    fn copy_into(&self, partial: &Path, files: &Files, found: &Found) -> Result<(), Failure> {
        let db = match copy_rows(&self.db, partial) {
            // It cannot read every page of the results, and the rest is whole.
            Err(Failure::Database(e)) if !found.is_sound && is_malformed(&e) => {
                File::create(partial)?;
                copy_without(&self.db, partial, &RESULTS)?
            }
            copied => copied?,
        };
        if !found.indexes.is_empty() {
            index_again(&db, &found.indexes)?;
        }
        // The seal of the copy is a new one, and must not hide damage.
        check_lists(&db)?;
        give_packs(&db, &self.files, files)?;
        meta::complete(&db)?;
        db.close().map_err(|(_, e)| e)?;
        Ok(())
    }
    /// Files beside the database that no row names: superseded packs and
    /// leftovers of interrupted work. Delete them only while nobody else is
    /// packing. Existing mappings of a deleted file stay valid on Unix.
    ///
    /// Only files with the random number of this copy in their name are listed.
    /// Those of another repository never are, whatever its name.
    pub fn unreferenced(&self) -> Result<Vec<PathBuf>, Failure> {
        let named: Vec<_> = self.packs()?.into_iter().map(|p| p.path).collect();
        let mut out = self.files.all()?;
        out.retain(|path| !named.contains(path));
        Ok(out)
    }
}
