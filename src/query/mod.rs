//! One typed, bounded path as a plan, and what runs it.
#[cfg(feature = "snapshot")]
mod ordered1;
mod search;

use crate::{Error, Id};

#[cfg(feature = "snapshot")]
pub use ordered1::{Projection, Report};
pub use search::{Answer, Found, Limits, Unanswered};

/// Most hops that a plan may ask for.
pub(crate) const MOST_HOPS: u8 = 16;

/// Conjunctive endpoint predicate. Absent fields accept all values.
#[derive(Default, Debug, PartialEq, Eq, Clone)]
pub struct Filter {
    /// Exact domain label.
    pub label: Option<String>,
    /// Exact logical identifier.
    pub id: Option<Id>,
}
impl Filter {
    fn accepts(&self, id: Id, label: &str) -> bool {
        self.label.as_ref().is_none_or(|l| l == label) && self.id.is_none_or(|only| only == id)
    }
}
/// Right-hand endpoint projection. Preserves one contribution per match.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Output {
    /// Complete node declaration.
    Node,
    /// Endpoint ID.
    Id,
    /// Count all matching paths.
    Count,
}
/// One typed, bounded path. The parser and direct callers use this same plan.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Query {
    /// Left endpoint.
    pub from: Filter,
    /// Right endpoint.
    pub to: Filter,
    /// Follow incoming uses instead of outgoing uses.
    pub reverse: bool,
    /// Exact relationship type for each hop.
    pub role: String,
    /// Minimum inclusive number of hops.
    pub min: u8,
    /// Maximum inclusive number of hops (up to 16).
    pub max: u8,
    /// How to expose matching endpoints.
    pub output: Output,
}
impl Query {
    /// Refuse a plan whose number of hops is empty or too large.
    fn check(&self) -> Result<(), Error> {
        let is_bounded = 0 < self.min && self.min <= self.max && self.max <= MOST_HOPS;
        is_bounded.then_some(()).ok_or(Error::Limit)
    }
}
