//! What a file is, so that a command can say what it was given.
use knotrail::{
    journal::Journal,
    ordered2::{Recognised, Repository},
};
use knotrail_cli::{Result, CAP};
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
            Self::Repository => "an ordered2 repository",
            Self::Older => "a repository of an older format, written by v0.4 to v0.8",
            Self::Pack => "a pack of an ordered2 repository",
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
                Recognised::Other => Self::Database,
            },
        )
    }
    /// What can be done with it instead.
    const fn hint(self) -> &'static str {
        match self {
            Self::Snapshot => "Use inspect, verify, query or view",
            Self::Journal => "Use audit, restore or migrate",
            Self::Older => "knotrail-convert converts it",
            Self::Repository => "Use inspect, log, show, diff, audit, reach or why",
            Self::Pack => {
                "Name the repository, which is the file beside it that its name begins with"
            }
            Self::Directory => "The repository of a live graph is graph.db in its directory",
            Self::Database | Self::Unknown => "See knotrail --help",
        }
    }
    /// Refuse a file of another kind than a command reads.
    pub fn expect(self, file: &str, command: &str) -> Result<()> {
        let found = Self::of(file)?;
        if found == self || self == Self::Journal && is_journal(file) {
            return Ok(());
        }
        Err(format!(
            "{file} is {found}, and {command} reads {self}. {}",
            found.hint()
        ))
    }
}
/// Asks for the first thing that every journal has.
fn is_journal(file: &str) -> bool {
    Journal::read_only(Path::new(file), CAP).is_ok_and(|journal| journal.head().is_ok())
}
