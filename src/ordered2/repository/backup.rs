//! Copies of a repository, and files that it does not need.
use super::{
    files::{exists, replace, take, unread, Files},
    heads,
    meta::{self, may_write, random},
    notes, seal,
    segments::{packs, Listing},
    sessions, sql, Durability, Repository,
};
use crate::{
    database::{connect, plain, sibling, JOURNAL, LOG_FILE},
    ordered2::{
        place::{at, directory, target},
        Failure,
    },
    Error,
};
use rusqlite::{Connection, OpenFlags};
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
/// Say in the header of a closed database that it has a write-ahead log, as
/// `PRAGMA journal_mode=WAL` does. Opening it for writing would do that later,
/// under its name, and a process that is stopped then leaves a journal to undo.
pub(super) fn use_log(file: &mut File) -> io::Result<()> {
    file.seek(SeekFrom::Start(FORMAT_VERSIONS))?;
    file.write_all(&[WITH_LOG; 2])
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
    /// Lists and segments that are out of order or not whole are refused as
    /// [`Failure::Damaged`], and nothing is written. So a backup never hides that. See
    /// [`Self::recover`].
    ///
    /// Inside [`Self::look`] this is refused as [`Error::Unsupported`].
    pub fn backup(&self, to: &Path) -> Result<Repository, Failure> {
        if self.is_looking() {
            return Err(Error::Unsupported.into());
        }
        // Whoever does not know everything may not make another repository of it.
        self.sealed(|db| {
            may_write(db, &self.files.file)?;
            check_lists(db)
        })?;
        let to = path::absolute(target(to))?;
        free(&to)?;
        let copy = random(&self.db)?;
        let files = Files { file: to, copy };
        let done = files.write_new(take, |partial, mut file| {
            files.has_links(partial)?;
            self.copy_into(partial, &files)?;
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
    /// Fill an empty file, which is complete only when its packs are there.
    fn copy_into(&self, partial: &Path, files: &Files) -> Result<(), Failure> {
        let db = copy_rows(&self.db, partial)?;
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
