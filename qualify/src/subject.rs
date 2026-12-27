//! What a consumer supplies.
use knotrail::{
    compute::{Codec, Operations, Options},
    ordered2::Edit,
    snapshot::Id,
};

/// A graph, its operations and how to write down their values.
pub struct Subject<'s, O: Operations, C> {
    /// Makes the operations afresh. Contenders share nothing, so an operation
    /// that remembers something shows.
    pub operations: &'s dyn Fn() -> O,
    /// Encodes every bit of a value. Results are compared by these bytes and
    /// not by [`Operations::identity`], which may be what is wrong.
    pub codec: &'s dyn Fn() -> C,
    /// Edits that declare the first graph.
    pub graph: Vec<Edit>,
    /// Values supplied at the only tick.
    pub observed: Vec<(Id, O::Value)>,
    /// Bounds for each session.
    pub options: Options,
}
impl<O: Operations, C: Codec<Value = O::Value>> Subject<'_, O, C> {
    pub(crate) fn encode(&self, value: &O::Value) -> Vec<u8> {
        (self.codec)().encode(value)
    }
}
