//! Failures that involve something outside the graph.
use crate::snapshot::Error;
use std::{error, fmt, io};

/// Why reading from or writing to an outside place did not complete.
#[derive(Debug)]
pub enum Failure {
    /// Missing, invalid, stale or oversized graph content.
    Graph(Error),
    /// A file or other destination failed. Discard incomplete output.
    Io(io::Error),
    /// SQLite failed. Reopen and check the head before retrying.
    #[cfg(feature = "sqlite")]
    Database(rusqlite::Error),
}
impl fmt::Display for Failure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Graph(_) => "the graph's content was refused",
            Self::Io(_) => "a file or other destination failed",
            #[cfg(feature = "sqlite")]
            Self::Database(_) => "the database failed",
        })
    }
}
impl error::Error for Failure {
    fn source(&self) -> Option<&(dyn error::Error + 'static)> {
        Some(match self {
            Self::Graph(e) => e,
            Self::Io(e) => e,
            #[cfg(feature = "sqlite")]
            Self::Database(e) => e,
        })
    }
}
impl From<Error> for Failure {
    fn from(e: Error) -> Self {
        Self::Graph(e)
    }
}
impl From<io::Error> for Failure {
    fn from(e: io::Error) -> Self {
        Self::Io(e)
    }
}
impl From<io::ErrorKind> for Failure {
    fn from(e: io::ErrorKind) -> Self {
        Self::Io(e.into())
    }
}
#[cfg(feature = "sqlite")]
impl From<rusqlite::Error> for Failure {
    fn from(e: rusqlite::Error) -> Self {
        Self::Database(e)
    }
}
