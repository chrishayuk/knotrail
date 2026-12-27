//! Names that every layer shares.
#[cfg(feature = "digest")]
use sha2::{Digest, Sha256};
use std::{error, fmt};

/// Names content by its SHA-256. Equal content has an equal pin.
pub type Pin = [u8; 32];
/// Names an occurrence or a use within one graph. Always positive.
///
/// Two graphs can give the same number to different things, so a reference
/// from outside needs the graph's commit or root as well.
pub type Id = u64;
/// Why content was refused. Discard any partial output.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Error {
    /// Required representation or operation unsupported.
    Unsupported,
    /// Something moved on, such as a branch, or it is not the one that was
    /// expected. Look again before trying again.
    Stale,
    /// The content does not have the digest that names it. Trying again does not
    /// help.
    Damaged,
    /// Malformed directory, value or directed use.
    Invalid,
    /// A required occurrence is unavailable.
    Missing,
    /// Declared bounds exhausted.
    Limit,
    /// Unsupported query syntax.
    Syntax,
    /// A file or database that holds the content could not be read. This says
    /// nothing about what is in it.
    Unread,
}
impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Unsupported => "this representation or operation is not supported",
            Self::Stale => "something moved on, or this is not the one expected",
            Self::Damaged => "the content is damaged, or is not what its digest says",
            Self::Invalid => "a record, value or use is malformed",
            Self::Missing => "something required is not there",
            Self::Limit => "a declared bound is exceeded",
            Self::Syntax => "the query syntax is not supported",
            Self::Unread => "the storage could not be read",
        })
    }
}
impl error::Error for Error {}
/// A pin as it is written down.
#[cfg(feature = "ordered2")]
pub(crate) struct Hex<'a>(pub &'a Pin);
#[cfg(feature = "ordered2")]
impl fmt::Debug for Hex<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.iter().try_for_each(|byte| write!(f, "{byte:02x}"))
    }
}
/// Content identity. Callers must obtain trusted expectations independently.
#[cfg(feature = "digest")]
pub fn pin(bytes: &[u8]) -> Pin {
    Sha256::digest(bytes).into()
}
