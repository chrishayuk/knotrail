//! Incremental execution over `ordered2` graphs. The API can change before 1.0.
//!
//! An occurrence is an operation and its ordered uses are its inputs. The
//! consumer supplies what operations do through [`Operations`]. This module
//! decides what must run, in which order, and what can be kept.
//!
//! Every result is identified by its **cause**: a digest of the operation, its
//! ordered uses, what it depends on in its inputs and anything supplied from
//! outside.
//! A result is reused only when its cause is unchanged. Two equal outputs with
//! different causes are different results, because later computation can tell
//! them apart.
//!
//! An edit can change the graph, a value and the evidence behind a value, each
//! without the others. A use that needs only the value can say so with
//! [`Dependence::Value`]. Its reader is then kept when only the evidence
//! changed. The **provenance** of every result still covers all of its history,
//! and is brought up to date without running anything.
//!
//! A change marks every result it can reach as stale. Evaluation then runs
//! only what is wanted. Computation proceeds in ticks, one per observation. A
//! use can read its target's result from an earlier tick, so state and delayed
//! effects are ordinary dependencies.
//!
//! An operation can wait. It is then pending, which is a result with a cause like
//! any other, so whatever ends the wait changes that cause and wakes it.
//!
//! Operations can also propose edits to the graph. [`Evolution`] applies them
//! from the next tick on, so a graph that learns can still be rebuilt exactly
//! from its first commit and the evidence.
//!
//! Causes also make caches safe. A missing or evicted result costs time and
//! never changes an answer.
//!
//! A [`Budget`] bounds each call with everything it wakes, and lets the caller
//! stop it. A refused call changes no result.
//!
//! | Layer | Modules |
//! |---|---|
//! | What a caller holds | `evolution`, `session`, `probe`, `sessions`, `trace` |
//! | What a session was told | `log` |
//! | What must run | `reach`, `order`, `pass`, `step`, `trail` |
//! | What is kept beside a graph | `index` |
//! | What is known | `state`, `revisions`, `editors`, `evidence`, `timeline`, `stale`, `memo`, `rows` |
//! | What a call may spend | `budget`, `meter` |
//! | Identity and the consumer's side | `cause`, `operation`, `refusal` |
#[cfg(feature = "sqlite")]
mod bases;
mod basis;
mod budget;
mod cause;
mod check;
mod codec;
mod contract;
mod dirty;
mod editors;
mod evidence;
mod evolution;
mod evolution_again;
mod evolution_probe;
mod grow;
mod index;
mod log;
mod lost;
mod memo;
mod meter;
mod names;
mod operation;
mod options;
mod order;
mod pass;
mod past;
mod probe;
mod reach;
mod refusal;
mod revisions;
mod rows;
mod runs;
mod session;
#[cfg(feature = "sqlite")]
mod sessions;
mod stale;
mod state;
mod step;
mod timeline;
mod topics;
mod trace;
mod trail;
mod unread;
mod unwind;
mod window;

#[cfg(feature = "sqlite")]
pub use bases::{BaseTrust, Refuted, Suspect, Unsure};
pub use basis::{Basis, Given, Used};
pub use budget::{Budget, Measure, Resource, Spent, Stop, Work};
pub use cause::CAUSE_VERSION;
pub use check::{Checked, Mismatch};
pub use codec::Codec;
pub use contract::ExecutionContract;
pub use evidence::Observed;
pub use evolution::{Evolution, Evolve, Evolved};
pub use evolution_again::{Amend, Misplaced, NoPlace, Relearned, Supply, Trust};
pub use evolution_probe::EvolutionProbe;
pub use index::{DeclaredIndex, Index, OrderIndex};
#[cfg(feature = "sqlite")]
pub use log::tables;
pub use log::{
    Begin, Checkpoint, Entry, Fact, Finding, Kind, Log, Receipt, Saved, Serving, Standing, Subject,
    Unadmitted, Unmade, Unread,
};
pub use operation::{Call, Dependence, Input, Methods, Operations, Read, Topic, Wait};
pub use options::Options;
pub use probe::{Effect, Probe};
pub use refusal::{Absent, Refusal, Unindexed};
pub use session::{Evaluation, Schedule, Session, Settling, Status};
#[cfg(feature = "sqlite")]
pub use sessions::{Changed, Corrected, Origin, Sessions, Uncorrected, Unopened};
pub use trace::{Outcome, Trace};

/// One operation at one tick, ordered by tick.
type Place = (u64, crate::Id);
