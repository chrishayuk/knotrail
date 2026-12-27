//! Values as bytes.
use crate::Pin;

/// Converts a consumer's values to and from bytes.
pub trait Codec: Send + Sync {
    /// The same type as [`super::Operations::Value`].
    type Value;
    /// Names how values are written. Change it whenever [`decode`](Codec::decode)
    /// would read bytes of the earlier codec as something else. A codec that
    /// still reads them rightly keeps its version.
    ///
    /// Saved results of another version are not used, and a [log](super::Log) of
    /// another version is refused. Evidence in an `Archive` does not say which
    /// codec wrote it.
    fn version(&self) -> Pin;
    /// Every bit that [`super::Operations::identity`] covers.
    fn encode(&self, value: &Self::Value) -> Vec<u8>;
    /// None for bytes this codec does not understand.
    fn decode(&self, bytes: &[u8]) -> Option<Self::Value>;
}
