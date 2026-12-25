//! Why each operation ran or did not.
use crate::snapshot::{Id, Pin};
use std::collections::BTreeMap;

/// What happened to one operation at one tick.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// It ran, with this new cause.
    Ran(Pin),
    /// A dependency was in reach of the change but the cause is the same.
    SameCause(Pin),
    /// An earlier pass produced this cause and the result was still held.
    Remembered(Pin),
    /// A value was supplied in its place.
    Replaced(Pin),
    /// Nothing in reach of the change leads here. Its result stands.
    OutOfReach,
}
/// The complete account of one pass.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Trace {
    pub(super) events: BTreeMap<(u64, Id), Outcome>,
}
impl Trace {
    /// What happened to an operation at a tick.
    pub fn outcome(&self, tick: u64, node: Id) -> Outcome {
        let event = self.events.get(&(tick, node));
        event.copied().unwrap_or(Outcome::OutOfReach)
    }
    /// Operations examined, by tick and then occurrence.
    pub fn events(&self) -> impl Iterator<Item = (u64, Id, Outcome)> + '_ {
        self.events
            .iter()
            .map(|((tick, node), o)| (*tick, *node, *o))
    }
    /// Number of operations that ran.
    pub fn ran(&self) -> usize {
        let ran = |o: &&Outcome| matches!(o, Outcome::Ran(_));
        self.events.values().filter(ran).count()
    }
}
