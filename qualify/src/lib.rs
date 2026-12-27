//! Checks incremental execution on a consumer's own graph and operations.
//!
//! A consumer describes itself as a [`Subject`] and makes changes through a
//! [`Qualification`]. Every change is followed by four contenders:
//!
//! | Contender | What it is |
//! |---|---|
//! | Early | A session that stops where values stay the same |
//! | Full | A session that follows every change to the end |
//! | Cold | A new session that starts from nothing |
//! | Plain | A loop over the graph that uses no part of the engine |
//!
//! Every result of the first three is compared with the last, byte for byte,
//! and causes and provenance with those of the cold run. The suite knows
//! nothing about what the operations do.
//!
//! It covers operations within one tick. Delayed uses, candidates, waiting and
//! topics are refused, because [`plain`] does not evaluate them.
//!
//! A consumer with a reference of its own, over any number of ticks, can use
//! [`expect`] to check what no comparison of values shows: where operations
//! ran, how often, and whether equal causes mean equal inputs.
mod change;
mod compare;
mod dice;
mod engine;
pub mod expect;
mod meter;
pub mod plain;
mod qualification;
mod repeat;
mod report;
mod restart;
mod subject;
mod truth;

pub use change::{exchanged, Change, Expect, Step, Way};
pub use compare::{Contender, Finding, What};
pub use dice::Dice;
pub use engine::Cost;
pub use meter::Meter;
pub use qualification::Qualification;
pub use repeat::{repeat, Repeated, Who};
pub use report::{Line, Report};
pub use restart::Restart;
pub use subject::Subject;

/// Why the suite itself could not go on. What it finds wrong is in the report.
pub type Outcome<T> = Result<T, Box<dyn std::error::Error>>;
