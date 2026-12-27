//! What a file is, so that a command can say what it was given.
use knotrail::{
    journal::Journal,
    ordered2::{Failure, Repository},
};
use knotrail_cli::{Result, CAP};
use std::{
    fmt,
    fs::{self, File},
    io::{ErrorKind, Read},
    path::Path,
    thread,
    time::{Duration, SystemTime},
};

/// How often to begin again if somebody writes meanwhile, and after how long.
const TRIES: usize = 10;
const PAUSE: Duration = Duration::from_millis(20);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Snapshot,
    Journal,
    Repository,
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
            () if is(start::DATABASE) => return steady(file, || Self::of_database(file)),
            () => Self::Unknown,
        })
    }
    fn of_database(file: &str) -> Result<Self> {
        let is_empty = Repository::read_only(Path::new(file))
            .and_then(|repository| Ok(repository.branches()?.is_empty()));
        match is_empty {
            Ok(false) => Ok(Self::Repository),
            // Before 0.8 the library could add its tables to a journal.
            Ok(true) if is_journal(file) => Ok(Self::Journal),
            Ok(true) => Ok(Self::Repository),
            Err(Failure::Io(e)) if e.kind() == ErrorKind::Unsupported => match is_journal(file) {
                true => Ok(Self::Journal),
                false => Ok(Self::Database),
            },
            Err(e) => Err(format!("{file} cannot be read: {e}")),
        }
    }
    /// What can be done with it instead.
    const fn hint(self) -> &'static str {
        match self {
            Self::Snapshot => "Use inspect, verify, query or view",
            Self::Journal => "Use audit, restore or migrate",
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
/// Length and time of the files that a publication changes.
fn stamp(file: &str) -> [Option<(u64, SystemTime)>; 2] {
    ["", "-wal"].map(|suffix| {
        let info = fs::metadata(format!("{file}{suffix}")).ok()?;
        Some((info.len(), info.modified().ok()?))
    })
}
/// Read a database, and again if another process spoiled that. With a log there
/// before and after, SQLite has kept both apart, and only a failure counts.
pub fn steady<T>(file: &str, read: impl Fn() -> Result<T>) -> Result<T> {
    for _ in 0..TRIES {
        let before = stamp(file);
        let found = read();
        let after = stamp(file);
        let has_log = [&before, &after]
            .iter()
            .all(|[_, log]| log.is_some_and(|log| log.0 > 0));
        if before == after || found.is_ok() && has_log {
            return found;
        }
        thread::sleep(PAUSE);
    }
    Err(format!("{file} keeps changing. Try again"))
}
