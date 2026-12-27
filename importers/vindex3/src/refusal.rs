//! Why a container is not imported.
use knotrail_import::Defect;
use std::{fmt, io, path::PathBuf};

/// Why a container is not imported.
#[derive(Debug)]
#[non_exhaustive]
pub enum Refusal {
    /// A file could not be read.
    File(PathBuf, io::Error),
    /// Metadata is malformed, repeats a name or has the wrong shape.
    Json(PathBuf, serde_json::Error),
    /// Metadata is larger than this crate reads.
    TooLarge(PathBuf),
    /// Something that this crate does not know, and that could change what the
    /// rest means.
    Unsupported(String),
    /// Two parts of the container contradict each other.
    Inconsistent(String),
    /// Bytes do not match their declared digest.
    Digest(PathBuf),
    /// The declarations do not form a graph.
    Graph(Defect),
}
impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::File(path, e) => write!(f, "{}: {e}", path.display()),
            Self::Json(path, e) => write!(f, "{}: {e}", path.display()),
            Self::TooLarge(path) => write!(f, "{}: too much metadata", path.display()),
            Self::Unsupported(what) => write!(f, "not supported: {what}"),
            Self::Inconsistent(what) => write!(f, "inconsistent: {what}"),
            Self::Digest(path) => write!(f, "{}: wrong digest", path.display()),
            Self::Graph(defect) => defect.fmt(f),
        }
    }
}
impl std::error::Error for Refusal {}
impl From<Defect> for Refusal {
    fn from(defect: Defect) -> Self {
        Self::Graph(defect)
    }
}
/// Refuse unless two parts agree.
pub(crate) fn agree(is_so: bool, what: impl Into<String>) -> Result<(), Refusal> {
    match is_so {
        true => Ok(()),
        false => Err(Refusal::Inconsistent(what.into())),
    }
}
/// Refuse unless this is something the crate knows.
pub(crate) fn known(is_so: bool, what: impl Into<String>) -> Result<(), Refusal> {
    match is_so {
        true => Ok(()),
        false => Err(Refusal::Unsupported(what.into())),
    }
}
