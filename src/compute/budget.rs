//! What one call may spend, and what it did spend.
use std::{fmt, sync::Arc};

/// Amounts of work. As a bound, each field is the most allowed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Work {
    /// Operations.
    pub operations: u64,
    /// Uses looked at, whether or not anything was read through them.
    pub reads: u64,
    /// Units declared by [`super::Operations::cost`].
    pub cost: u64,
    /// Size of results, as measured by [`super::Operations::size`].
    pub bytes: u64,
    /// Edits proposed to the graph.
    pub edits: u64,
}
impl Work {
    /// No bound at all.
    pub const UNLIMITED: Self = Self {
        operations: u64::MAX,
        reads: u64::MAX,
        cost: u64::MAX,
        bytes: u64::MAX,
        edits: u64::MAX,
    };
    pub(super) fn plus(self, more: Self) -> Self {
        Self {
            operations: self.operations.saturating_add(more.operations),
            reads: self.reads.saturating_add(more.reads),
            cost: self.cost.saturating_add(more.cost),
            bytes: self.bytes.saturating_add(more.bytes),
            edits: self.edits.saturating_add(more.edits),
        }
    }
    /// What is left of a bound. One that allows everything still does.
    #[cfg(feature = "sqlite")]
    fn minus(self, spent: &Self) -> Self {
        let left = |most: u64, spent: u64| match most {
            u64::MAX => most,
            _ => most.saturating_sub(spent),
        };
        Self {
            operations: left(self.operations, spent.operations),
            reads: left(self.reads, spent.reads),
            cost: left(self.cost, spent.cost),
            bytes: left(self.bytes, spent.bytes),
            edits: left(self.edits, spent.edits),
        }
    }
    /// How much of one resource this is.
    pub fn of(&self, resource: Resource) -> u64 {
        match resource {
            Resource::Operations => self.operations,
            Resource::Reads => self.reads,
            Resource::Cost => self.cost,
            Resource::Bytes => self.bytes,
            Resource::Edits => self.edits,
        }
    }
    /// The first resource of which this is more than allowed.
    pub(super) fn excess(&self, allowed: &Self) -> Option<Resource> {
        let pairs = [
            (Resource::Operations, self.operations, allowed.operations),
            (Resource::Reads, self.reads, allowed.reads),
            (Resource::Cost, self.cost, allowed.cost),
            (Resource::Bytes, self.bytes, allowed.bytes),
            (Resource::Edits, self.edits, allowed.edits),
        ];
        let over = pairs.into_iter().find(|(_, spent, most)| spent > most);
        over.map(|(resource, ..)| resource)
    }
}
/// A field of [`Work`]. Later versions can count more, so a `match` needs an
/// arm for the rest.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Resource {
    /// See [`Work::operations`].
    Operations,
    /// See [`Work::reads`].
    Reads,
    /// See [`Work::cost`].
    Cost,
    /// See [`Work::bytes`].
    Bytes,
    /// See [`Work::edits`].
    Edits,
}
impl fmt::Display for Resource {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Operations => "operations",
            Self::Reads => "reads",
            Self::Cost => "units of cost",
            Self::Bytes => "bytes of results",
            Self::Edits => "edits",
        })
    }
}
/// The ways to measure a call. A `match` needs an arm for the rest.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Measure {
    /// What the answer takes. Every result that the call establishes counts in
    /// full, once at each tick, whether it ran or was found in memory or among
    /// what is saved. So a full cache allows no more than an empty one.
    Logical,
    /// What was really done. Each repeated look at a use counts again, and a
    /// result that was found costs no operation.
    Physical,
    /// The logical work of computing what the call needs and what a session that
    /// never stopped still has. Only one that was [made again](super::Log::session)
    /// or that [holds only so many ticks](super::Options::held_ticks) has such work.
    /// It has a bound of its own, [`super::Options::restoring`], and is not part of
    /// [`Measure::Logical`], so that one refuses the same calls.
    Restoring,
    /// The operations examined in one pass, which [`super::Options::operations`] bounds.
    /// Only [`super::Refusal::NoProgress`] names it.
    Pass,
}
impl fmt::Display for Measure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Logical => "logical",
            Self::Physical => "physical",
            Self::Restoring => "restoring",
            Self::Pass => "examined",
        })
    }
}
/// Asked again and again during a call. Once it returns true the call stops.
///
/// It can watch a flag, a clock or both. It is asked before each row is read
/// and each operation runs, possibly from several threads, so keep it cheap.
pub type Stop = Arc<dyn Fn() -> bool + Send + Sync>;

/// What each call to a session or an evolution may spend, everything that it
/// wakes included. A call that would need more is refused and changes no result.
/// Results that it completed may still be remembered, so repeating it can take
/// less physical work.
#[derive(Clone)]
pub struct Budget {
    /// Bound on [`Measure::Logical`]. Whether this refuses a call never depends on
    /// caches or on the number of workers.
    ///
    /// After [opening a saved session](super::Sessions::open) it does not depend either
    /// on results that the limit in bytes dropped or that were damaged, if nothing was
    /// in doubt at the save. Bringing them back is [`Measure::Restoring`]. It has a
    /// bound of its own, [`super::Options::restoring`], and [`Spent::restoring`] says
    /// how much it was. If something was in doubt and any result is gone, all of it
    /// counts as that, and less is refused here than without a stop.
    pub logical: Work,
    /// Bound on [`Measure::Physical`].
    pub physical: Work,
    /// Lets the caller end a call early.
    pub stop: Option<Stop>,
}
impl Budget {
    /// Allows everything.
    pub const UNLIMITED: Self = Self {
        logical: Work::UNLIMITED,
        physical: Work::UNLIMITED,
        stop: None,
    };
    /// What is left of this for the next step of the same call.
    #[cfg(feature = "sqlite")]
    pub(super) fn after(&self, spent: &Spent) -> Self {
        Self {
            logical: self.logical.minus(&spent.logical),
            physical: self.physical.minus(&spent.physical),
            stop: self.stop.clone(),
        }
    }
}
impl fmt::Debug for Budget {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Budget")
            .field("logical", &self.logical)
            .field("physical", &self.physical)
            .field("can_stop", &self.stop.is_some())
            .finish()
    }
}
impl Default for Budget {
    fn default() -> Self {
        Self::UNLIMITED
    }
}
/// What the last call spent, also if it was refused.
///
/// It is never more than was allowed: what did not fit was not done. After a
/// refusal, physical reads can vary with the number of workers.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Spent {
    /// See [`Measure::Logical`].
    pub logical: Work,
    /// See [`Measure::Physical`].
    pub physical: Work,
    /// See [`Measure::Restoring`].
    pub restoring: Work,
    /// Results that the call put in doubt and that were not in doubt before,
    /// whether or not it looked at them.
    pub invalidated: u64,
    /// Changes to the session that were taken back.
    pub undone: u64,
}
