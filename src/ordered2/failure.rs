//! Failures that involve something outside the graph.
use crate::snapshot::Error;
use std::io;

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
