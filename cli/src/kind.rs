//! What a file is, so that a command can say what it was given.
use crate::{Result, CAP};
use knotrail::{
    journal::Journal,
    ordered2::{Recognised, Repository},
};
use std::{
    fmt,
    fs::{self, File},
    io::{ErrorKind, Read},
    path::Path,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Snapshot,
    Journal,
    Repository,
    /// A repository that a version before 0.9 wrote.
    Older,
    /// Sessions that a version before 0.9 saved in a file of their own.
    Sessions,
    /// Part of a repository, in a file of its own.
    Pack,
    Database,
    Directory,
    Unknown,
}
/// How files begin.
mod start {
    pub const SNAPSHOT: &[u8] = b"QLMCSR01";
    pub const DATABASE: &[u8] = b"SQLite format 3\0";
    pub const PACK: &[u8] = b"KTSEG";
    pub const LONGEST: u64 = 16;
}
impl fmt::Display for Kind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Snapshot => "an ordered1 snapshot",
            Self::Journal => "an ordered1 journal",
            Self::Repository => "a repository",
            Self::Older => "a repository of an older format, written by v0.4 to v0.8",
            Self::Sessions => "a file of sessions saved by v0.4 to v0.8",
            Self::Pack => "a pack of a repository",
            Self::Database => "a SQLite database of something else",
            Self::Directory => "a directory",
            Self::Unknown => "nothing that knotrail knows",
        })
    }
}
impl Kind {
    /// Look at a file without changing it or anything beside it.
    pub fn of(file: &str) -> Result<Self> {
        let unread = |e: std::io::Error| match e.kind() {
            ErrorKind::NotFound => format!("there is no file {file}"),
            _ => format!("{file} cannot be read: {e}"),
        };
        let info = fs::metadata(file).map_err(unread)?;
        if info.is_dir() {
            return Ok(Self::Directory);
        }
        if !info.is_file() {
            return Err(format!("{file} is not a regular file"));
        }
        let mut begins = vec![];
        let read = File::open(file).map(|file| file.take(start::LONGEST));
        read.and_then(|mut start| start.read_to_end(&mut begins))
            .map_err(unread)?;
        let is = |start| begins.starts_with(start);
        Ok(match () {
            () if is(start::SNAPSHOT) => Self::Snapshot,
            () if is(start::PACK) => Self::Pack,
            () if is(start::DATABASE) => return Self::of_database(file),
            () => Self::Unknown,
        })
    }
    fn of_database(file: &str) -> Result<Self> {
        let what = Repository::recognise(Path::new(file));
        Ok(
            match what.map_err(|e| format!("{file} cannot be read: {e}"))? {
                Recognised::Repository => Self::Repository,
                // Before 0.8 the library could add its tables to a journal.
                _ if is_journal(file) => Self::Journal,
                Recognised::Older => Self::Older,
                Recognised::Sessions => Self::Sessions,
                Recognised::Other => Self::Database,
            },
        )
    }
    /// What can be done with it instead.
    const fn hint(self) -> &'static str {
        match self {
            Self::Snapshot | Self::Journal => "Turn it into one with knotrail-convert",
            Self::Older => "knotrail-convert converts it",
            Self::Sessions => "This version does not read it. knotrail v0.8 does",
            Self::Pack => {
                "Name the repository, which is the file beside it that its name begins with"
            }
            Self::Directory => "The repository of a live graph is graph.db in its directory",
            Self::Repository | Self::Database | Self::Unknown => "See knotrail --help",
        }
    }
    /// Refuse whatever is no repository.
    pub fn expect_repository(file: &str) -> Result<()> {
        match Self::of(file)? {
            Self::Repository => Ok(()),
            older @ Self::Older => Err(format!("{file} is {older}. {}", older.hint())),
            found => Err(format!(
                "{file} is {found} and not a repository. {}",
                found.hint()
            )),
        }
    }
}
/// Asks for the first thing that every journal has.
fn is_journal(file: &str) -> bool {
    Journal::read_only(Path::new(file), CAP).is_ok_and(|journal| journal.head().is_ok())
}
