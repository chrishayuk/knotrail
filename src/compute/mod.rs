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
//! Computation proceeds in ticks, one per observation. A use can read its
//! target's result from an earlier tick, so state and delayed effects are
//! ordinary dependencies. A failed pass leaves the session as it was.
//!
//! | Module | Decides |
//! |---|---|
//! | `session` | What a change, an observation or an intervention starts from |
//! | `plan` | Which operations a change can reach, and their order |
//! | `pass` | Runs one plan and collects tentative results |
//! | `timeline`, `memo` | Where results are kept |
//! | `cause`, `operation`, `trace` | Identity, the consumer's side, explanation |
mod cause;
mod memo;
mod operation;
mod pass;
mod plan;
mod session;
mod timeline;
mod trace;

pub use operation::{Call, Input, Operations};
pub use session::{Limits, Refusal, Session};
pub use trace::{Outcome, Trace};
