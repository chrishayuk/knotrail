//! Values as bytes.

/// Converts a consumer's values to and from bytes.
pub trait Codec: Send + Sync {
    /// The same type as [`super::Operations::Value`].
    type Value;
    /// Every bit that [`super::Operations::identity`] covers.
    fn encode(&self, value: &Self::Value) -> Vec<u8>;
    /// None for bytes this codec does not understand.
    fn decode(&self, bytes: &[u8]) -> Option<Self::Value>;
}
