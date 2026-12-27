//! Copies of a repository, and files that it does not need.
use super::{
    files::{
        exists, files_of, has_links, is_pin, is_unfinished, pack_of, replace, take, unread,
        write_new, PACK, PARTIAL, PARTIAL_JOURNAL,
    },
    pins, sql, Durability, Repository,
};
use crate::{
    database::{connect, plain, sibling, JOURNAL, LOG_FILE},
    ordered2::{
        place::{directory, target},
        Failure,
    },
    Error,
};
use rusqlite::OpenFlags;
use std::{
    fs::{self, File},
    io,
    path::{self, Path, PathBuf},
};

impl Repository {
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
        write_new(to, take, |partial, file| {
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
            file.sync_all()?;
            Ok((to.to_path_buf(), ()))
        })?;
        let copy = Self::open(to, Durability::Device)?;
        File::open(directory(to))?.sync_all()?;
        Ok(copy)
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
