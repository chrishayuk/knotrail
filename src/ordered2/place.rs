//! Notices that an open database is no longer the file at its path.
use rusqlite::Connection;
use std::{
    fs,
    io::{self, ErrorKind},
    path::{Path, PathBuf},
};

/// Tells files apart that had the same path one after the other.
#[cfg(unix)]
type FileId = (u64, u64);
/// Only a missing file is noticed.
#[cfg(not(unix))]
type FileId = ();

fn file_id(path: &Path) -> io::Result<FileId> {
    let found = fs::metadata(path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        Ok((found.dev(), found.ino()))
    }
    #[cfg(not(unix))]
    {
        drop(found);
        Ok(())
    }
}
/// An error that names the file.
pub(crate) fn at(kind: ErrorKind, what: impl std::fmt::Display, file: &Path) -> io::Error {
    io::Error::new(kind, format!("{what}: {}", file.display()))
}
/// Where a database was when it was opened. None for one in memory.
#[derive(Debug)]
pub(crate) struct Place(Option<(PathBuf, FileId)>);
impl Place {
    pub fn of(db: &Connection) -> io::Result<Self> {
        // SQLite gives a full path, so a later change of directory is no matter.
        let path = db.path().filter(|path| !path.is_empty()).map(PathBuf::from);
        let id = path.map(|path| file_id(&path).map(|id| (path, id)));
        Ok(Self(id.transpose()?))
    }
    /// SQLite goes on writing to a file that was removed or replaced, where
    /// nobody finds it. So ask this before a write is reported as done.
    pub fn check(&self) -> io::Result<()> {
        let Some((path, opened)) = &self.0 else {
            return Ok(());
        };
        let what = match file_id(path) {
            Ok(id) if id == *opened => return Ok(()),
            Ok(_) => "the database was replaced since it was opened",
            Err(e) if e.kind() == ErrorKind::NotFound => "the database is no longer there",
            Err(e) => return Err(e),
        };
        Err(at(ErrorKind::NotFound, what, path))
    }
}
