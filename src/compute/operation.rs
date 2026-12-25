//! What a consumer supplies.
use crate::{
    ordered2::{Occurrence, Outgoing},
    snapshot::Pin,
};

/// Domain operations. Knotrail never interprets a value or a label.
///
/// Every operation must be a deterministic function of its [`Call`]. Anything
/// else it reads, such as a table or a random seed, must be covered by
/// [`Operations::version`].
pub trait Operations: Sync {
    /// A result, including any state that a later tick may read.
    type Value: Send + Sync;
    /// Why an operation refused.
    type Error: Send;

    /// Names the implementation and every outside resource it reads.
    fn version(&self) -> Pin;
    /// Compute one result.
    fn run(&self, call: Call<'_, Self::Value>) -> Result<Self::Value, Self::Error>;
    /// Names every bit of a value that any operation could read.
    fn identity(&self, value: &Self::Value) -> Pin;
    /// How many ticks back a use reads. Zero reads the current tick.
    fn delay(&self, _use: &Outgoing<'_>) -> u64 {
        0
    }
    /// Allow dependants to be kept when this operation runs again and gives a
    /// value with the same identity.
    ///
    /// This is safe only if the identity covers everything that can affect
    /// later computation. The default keeps causes apart.
    fn is_transparent(&self, _node: &Occurrence<'_>) -> bool {
        false
    }
}
/// Everything an operation may read.
#[derive(Debug)]
pub struct Call<'c, V> {
    /// The operation's own declaration.
    pub node: Occurrence<'c>,
    /// Uses in slot order with the results they read.
    pub inputs: &'c [Input<'c, V>],
    /// A value supplied for this occurrence at this tick.
    pub observed: Option<&'c V>,
}
/// One ordered input.
#[derive(Debug)]
pub struct Input<'c, V> {
    /// The use, with its weight, port and properties.
    pub edge: Outgoing<'c>,
    /// The result read. None before the first tick.
    pub value: Option<&'c V>,
}
