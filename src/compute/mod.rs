//! Experimental incremental execution over `ordered2` graphs.
//!
//! An occurrence is an operation and its ordered uses are its inputs. The
//! consumer supplies what operations do through [`Operations`]. This module
//! decides what must run, in which order, and what can be kept.
//!
//! Every result is identified by its **cause**: a digest of the operation, its
//! ordered uses, the causes of its inputs and anything supplied from outside.
//! A result is reused only when its cause is unchanged. Two equal outputs with
//! different causes are different results, because later computation can tell
//! them apart.
//!
//! A change marks every result it can reach as stale. Evaluation then runs
//! only what is wanted. Computation proceeds in ticks, one per observation. A
//! use can read its target's result from an earlier tick, so state and delayed
//! effects are ordinary dependencies.
//!
//! Causes also make caches safe. A missing or evicted result costs time and
//! never changes an answer.
//!
//! | Layer | Modules |
//! |---|---|
//! | What a caller holds | `session`, `archive`, `trace` |
//! | What must run | `reach`, `pass`, `step` |
//! | What is known | `evidence`, `timeline`, `stale`, `memo` |
//! | Identity and the consumer's side | `cause`, `operation`, `refusal` |
#[cfg(feature = "sqlite")]
mod archive;
mod cause;
mod evidence;
mod memo;
mod operation;
mod pass;
mod reach;
mod refusal;
mod session;
mod stale;
mod step;
mod timeline;
mod trace;

#[cfg(feature = "sqlite")]
pub use archive::{Archive, Codec};
pub use operation::{Call, Input, Operations, Read};
pub use refusal::{Limits, Refusal};
pub use session::{Evaluation, Session};
pub use trace::{Outcome, Trace};

/// One operation at one tick, ordered by tick.
type Place = (u64, crate::snapshot::Id);
