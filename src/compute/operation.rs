//! What a consumer supplies.
use super::meter::Meter;
use crate::{
    ordered2::{Occurrence, Outgoing},
    snapshot::{Id, Pin},
};
use std::sync::LazyLock;

/// Domain operations. Knotrail never interprets a value or a label.
///
/// Every method must be a deterministic function of its arguments. Anything
/// else it reads, such as a table or a random seed, must be covered by
/// [`Operations::version`].
pub trait Operations: Sync {
    /// A result, including any state that a later tick may read.
    type Value: Send + Sync;
    /// Why an operation refused.
    type Error: Send;

    /// Names the implementation and every outside resource it reads.
    fn version(&self) -> Pin;
    /// Compute one result. Everything in [`Operations::waits`] has arrived.
    fn run(&self, call: Call<'_, Self::Value>) -> Result<Self::Value, Self::Error>;
    /// Names every bit of a value that any operation could read.
    fn identity(&self, value: &Self::Value) -> Pin;
    /// How many ticks back a use reads. Zero reads the current tick.
    fn delay(&self, _use: &Outgoing<'_>) -> u64 {
        0
    }
    /// Whether a use is read only if [`Operations::select`] picks it.
    fn is_candidate(&self, _use: &Outgoing<'_>) -> bool {
        false
    }
    /// Pick which candidate uses to read, by edge ID, once the other inputs
    /// are known. Candidates are [`Read::Blocked`] in this call.
    ///
    /// A result does not depend on candidates left out. If its other inputs
    /// change, this is asked again, so a blocked use can become eligible.
    fn select(&self, call: &Call<'_, Self::Value>) -> Result<Vec<Id>, Self::Error> {
        let candidates = call.inputs.iter().filter(|i| self.is_candidate(&i.edge));
        Ok(candidates.map(|i| i.edge.id).collect())
    }
    /// What this operation still waits for. It runs once this is empty.
    ///
    /// The engine asks again whenever anything the operation could read has
    /// changed, whatever is named here. The answer only explains the wait, so
    /// a wrong one cannot lose a wake-up. Keep this cheap. It does not count
    /// as a run and is never archived.
    fn waits(&self, _call: &Call<'_, Self::Value>) -> Vec<Wait> {
        vec![]
    }
    /// Whether the operation can go on while this input is pending, as
    /// [`Read::Pending`]. Otherwise it waits for the input by itself, and
    /// neither `select`, `waits` nor `run` is called.
    fn accepts_pending(&self, _use: &Outgoing<'_>) -> bool {
        false
    }
    /// Allow dependants to be kept when this operation runs again and gives a
    /// value with the same identity.
    ///
    /// This is safe only if the identity covers everything that can affect
    /// later computation. The default keeps causes apart.
    fn is_transparent(&self, _node: &Occurrence<'_>) -> bool {
        false
    }
    /// How much a run costs, in units that the consumer chooses, for bounding
    /// it with a [`super::Budget`]. Asked before the run, and also when the
    /// result is reused, so like a result this may depend only on what the
    /// operation reads.
    fn cost(&self, _call: &Call<'_, Self::Value>) -> u64 {
        0
    }
    /// Approximate bytes a value occupies, for bounding memory. Override this
    /// for values that own heap memory.
    fn size(&self, value: &Self::Value) -> usize {
        size_of_val(value)
    }
}
/// Something that a pending operation waits for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Wait {
    /// A value supplied for the occurrence itself.
    Observation,
    /// The target of one of its uses, by edge ID.
    Use(Id),
    /// An edit to its own declaration or row, such as a use that is missing or
    /// one that must go.
    Declaration,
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
    pub(super) meter: &'c Meter,
}
impl<'c, V> Call<'c, V> {
    /// A call outside any session, for example to test an operation. Nothing
    /// stops it.
    pub fn new(node: Occurrence<'c>, inputs: &'c [Input<'c, V>], observed: Option<&'c V>) -> Self {
        static UNLIMITED: LazyLock<Meter> = LazyLock::new(Meter::default);
        Self {
            node,
            inputs,
            observed,
            meter: &UNLIMITED,
        }
    }
    /// Whether the caller wants the whole call to end. A long operation should
    /// ask now and then and return early, with any result or error. Nothing it
    /// returns is used after this was true.
    pub fn is_stopped(&self) -> bool {
        self.meter.is_stopped()
    }
}
/// One ordered input.
#[derive(Debug)]
pub struct Input<'c, V> {
    /// The use, with its weight, port and properties.
    pub edge: Outgoing<'c>,
    /// What it reads.
    pub read: Read<'c, V>,
}
impl<'c, V> Input<'c, V> {
    /// The result read, if there is one.
    pub fn value(&self) -> Option<&'c V> {
        match self.read {
            Read::Value(value) => Some(value),
            Read::BeforeStart | Read::Blocked | Read::Pending => None,
        }
    }
}
/// What a use reads.
#[derive(Debug)]
pub enum Read<'c, V> {
    /// A result.
    Value(&'c V),
    /// A tick before the first one.
    BeforeStart,
    /// Nothing, because the operation did not select this candidate.
    Blocked,
    /// An operation that still waits for something. Only uses for which
    /// [`Operations::accepts_pending`] holds ever read this.
    Pending,
}
