//! Failures that involve something outside the graph.
use crate::Error;
use std::{error, fmt, io};

/// What a repository says about itself, by the part that can be damaged alone.
#[cfg(feature = "sqlite")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Damage {
    /// Who it is, and what it has to hold. Nothing of it can be used.
    Repository,
    /// The names of branches and their tips.
    Branches,
    /// Notes about commits.
    Notes,
    /// The names of saved sessions.
    Sessions,
    /// Which segments are in the database, or their parts. Nothing is written then. If
    /// only their order is wrong, [`Repository::recover`](super::Repository::recover) makes
    /// a new repository of it.
    Segments,
}
/// Why reading from or writing to an outside place did not complete.
#[derive(Debug)]
#[non_exhaustive]
pub enum Failure {
    /// Missing, invalid, stale or oversized graph content.
    Graph(Error),
    /// A file or other destination failed. Discard incomplete output.
    Io(io::Error),
    /// SQLite failed. Reopen and check the head before retrying.
    #[cfg(feature = "sqlite")]
    Database(rusqlite::Error),
    /// Everything was written and committed, and something failed after that, such
    /// as finding the file under its name still. Do not write it again. Open the
    /// repository where its file is now.
    #[cfg(feature = "sqlite")]
    Committed(Box<Failure>),
    /// This part of a repository is not what it has to be. Something in it was
    /// changed or lost, so it cannot be said what was there. If it is neither the
    /// repository itself nor its segments, commits are whole, and can be loaded and
    /// opened by their pins.
    #[cfg(feature = "sqlite")]
    Damaged(Damage),
    /// Notes of this kind are the engine's own. Nothing was written.
    #[cfg(feature = "sqlite")]
    Reserved(String),
    /// SQLite's check of the whole file found this damage, now or in an earlier call on
    /// this [`Repository`](super::Repository), and nothing was written. If a compaction
    /// says so and only saved results or rows of ticks are damaged,
    /// `Sessions::forget_results` repairs them. It refuses anything else. Then nobody may
    /// write to the file any more. To keep it, copy the file itself while nothing has it
    /// open. Go on from an earlier backup. Without one,
    /// [`Repository::recover`](super::Repository::recover) makes a new repository if only the
    /// order of rows or an index is wrong.
    #[cfg(feature = "sqlite")]
    File(String),
    /// It cannot be read which commits a saved session needs. So a compaction
    /// dropped nothing.
    #[cfg(feature = "sqlite")]
    Unnamed {
        /// The name of the session.
        session: String,
        /// What cannot be read.
        why: Box<dyn error::Error + Send + Sync>,
    },
}
impl fmt::Display for Failure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Graph(e) => write!(f, "the graph was refused: {e}"),
            Self::Io(e) => write!(f, "a file or other destination failed: {e}"),
            #[cfg(feature = "sqlite")]
            Self::Database(e) => write!(f, "the database failed: {e}"),
            #[cfg(feature = "sqlite")]
            Self::Committed(e) => write!(f, "it was written, and then something failed: {e}"),
            #[cfg(feature = "sqlite")]
            Self::Damaged(part) => {
                const KEEP: &str = "To keep what is there, copy the file itself with its log and \
                                    its packs while nothing has it open";
                let what =
                    match part {
                        Damage::Repository => {
                            return write!(f, "the repository itself is damaged. {KEEP}")
                        }
                        Damage::Branches => "branches",
                        Damage::Notes => "notes",
                        Damage::Sessions => "saved sessions",
                        Damage::Segments => return f.write_str(
                            "the segments in the database are damaged or out of order. Take the \
                             last good backup. Without one, Repository::recover makes a new \
                             repository if only the order is wrong. Otherwise \
                             Repository::restore can save the branches that can still be read",
                        ),
                    };
                write!(
                    f,
                    "the list of {what} is damaged. The commits are not concerned, and can be \
                     opened by their pins. {KEEP}"
                )
            }
            #[cfg(feature = "sqlite")]
            Self::Reserved(kind) => write!(
                f,
                "nothing was written, because notes of the kind {kind:?} are the engine's own"
            ),
            #[cfg(feature = "sqlite")]
            Self::File(said) => write!(
                f,
                "nothing was written, because the file is damaged: {said}. If this was a \
                 compaction, `Sessions::forget_results` may repair it. If that is \
                 refused too, do not write to the file any more. To keep what is there, copy the \
                 file itself with its log and its packs while nothing has it open. Go on from an \
                 earlier backup. Without one, `Repository::recover` makes a new repository if \
                 only the order of rows, an index or the table of refutations is wrong"
            ),
            #[cfg(feature = "sqlite")]
            Self::Unnamed { session, why } => write!(
                f,
                "nothing was dropped, because it is not known which commits the saved session \
                 {session:?} needs: {why}"
            ),
        }
    }
}
impl error::Error for Failure {
    fn source(&self) -> Option<&(dyn error::Error + 'static)> {
        // The message has told these errors already.
        match self {
            Self::Graph(e) => e.source(),
            Self::Io(e) => e.source(),
            #[cfg(feature = "sqlite")]
            Self::Database(_)
            | Self::Damaged(_)
            | Self::File(_)
            | Self::Reserved(_)
            | Self::Unnamed { .. } => None,
            #[cfg(feature = "sqlite")]
            Self::Committed(e) => e.source(),
        }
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
#[cfg(feature = "sqlite")]
impl crate::read_only::Refusal for Failure {
    const REPAIR: &'static str = "opening it once with Repository::open repairs it, \
        or with Repository::create if it was stopped while creating. That writes to it, so copy \
        the file, its log and its packs first";

    fn refused(kind: io::ErrorKind, what: &str, file: &std::path::Path) -> Self {
        super::place::at(kind, what, file).into()
    }
    fn database(&self) -> Option<&rusqlite::Error> {
        match self {
            Self::Database(e) => Some(e),
            _ => None,
        }
    }
    fn is_missing(&self) -> bool {
        matches!(self, Self::Io(e) if e.kind() == io::ErrorKind::NotFound)
    }
}
