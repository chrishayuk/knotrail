//! Copies of a repository, and files that it does not need.
use super::{
    files::{exists, replace, take, unread, Files},
    heads,
    meta::{self, may_write, random},
    notes, seal,
    segments::{packs, put_in_order, Listing},
    sessions, sql, Durability, Repository,
};
use crate::{
    database::{connect, plain, sibling, JOURNAL, LOG_FILE},
    ordered2::{
        history::ancestry,
        place::{at, directory, target},
        Damage, Failure, Store, Verify,
    },
    Error,
};
use rusqlite::{Connection, OpenFlags};
use std::{
    fs::{self, File},
    io,
    path::{self, Path, PathBuf},
};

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
/// Everything that a copy holds, read from its own files. Its rows were moved, so nothing
/// is taken over from the original here.
fn check_whole(db: &Connection, files: &Files) -> Result<(), Failure> {
    seal::check(db)?;
    notes::check(db)?;
    sessions::check(db)?;
    let mut store = Store::new();
    for pack in packs(db, files)? {
        store.attach(fs::read(&pack.path)?, pack.pin, Verify::Now)?;
    }
    let mut listing = Listing::to_write(db)?;
    for held in &mut listing.0 {
        store.attach(held.whole(db)?, held.pin, Verify::Now)?;
    }
    for (_, tip, commits) in heads::all(db)? {
        let found = ancestry(&store, &[tip], usize::MAX)?.len();
        if i64::try_from(found) != Ok(commits) {
            return Err(Failure::Damaged(Damage::Branches));
        }
    }
    Ok(())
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
    /// **This is the way out if writing is refused as [`Damage::Segments`].** The copy has
    /// all rows of segments and parts in the order of their numbers, and this repository
    /// stays as it is. Such a copy is read back as a whole. If any object, branch, note
    /// or name of a session in it is not what it has to be, this is refused and leaves
    /// nothing. Nothing in the copy says that it was put in order. Ask
    /// [`Self::check_heads`] of this repository, which refuses the disorder.
    ///
    /// Inside [`Self::look`] this is refused as [`Error::Unsupported`].
    pub fn backup(&self, to: &Path) -> Result<Repository, Failure> {
        if self.is_looking() {
            return Err(Error::Unsupported.into());
        }
        // Whoever does not know everything may not make another repository of it.
        self.sealed(|db| may_write(db, &self.files.file))?;
        let to = path::absolute(target(to))?;
        free(&to)?;
        let copy = random(&self.db)?;
        let files = Files { file: to, copy };
        let done = files.write_new(take, |partial, file| {
            files.has_links(partial)?;
            self.copy_into(partial, &files)?;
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
        let name = plain(partial);
        let name = name.to_str().ok_or(io::ErrorKind::InvalidFilename)?;
        self.db.execute(sql::COPY, [name])?;
        let db = connect(partial, OpenFlags::empty())?;
        db.execute_batch(sql::NO_JOURNAL)?;
        // The seal of the copy is a new one, and must not hide damage.
        seal::check(&db)?;
        heads::all(&db)?;
        notes::check(&db)?;
        sessions::check(&db)?;
        let is_sorted = put_in_order(&db)?;
        meta::set_copy(&db, &files.copy)?;
        seal::renew(&db)?;
        for pack in packs(&db, files)? {
            files.write_new(replace, |partial, file| {
                let from = self.files.pack(&pack.pin);
                let copied = fs::copy(&from, partial).map_err(|e| unread(&e, &from))?;
                if copied != pack.length {
                    return Err(at(io::ErrorKind::InvalidData, "a pack was cut", &from).into());
                }
                file.sync_all()?;
                Ok((pack.path.clone(), ()))
            })?;
        }
        if is_sorted {
            check_whole(&db, files).map_err(|e| match e {
                Failure::Graph(_) => Failure::Damaged(Damage::Segments),
                e => e,
            })?;
        }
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
