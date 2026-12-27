//! Experimental. Replace part of a graph, but only with evidence.
//!
//! Name a region, propose edits to it and supply a [`Contract`]. Knotrail
//! checks that the replacement [fits](Misfit), shows both versions to the
//! contract and keeps what it saw in a [`Receipt`]. The contract reaches a
//! [`Verdict`]: accepted, rejected, not enough evidence to tell, or not the same
//! and still preferred. [`Panel`] is
//! a ready-made one that runs both versions on the same observations, and
//! [`Tolerant`] is one that lets you say which values are close enough.
//!
//! **Acceptance covers what the contract looked at and nothing else.** A
//! replacement that agrees today can differ after the next observation, or once
//! somebody edits the graph around it. Apply a stricter contract later with
//! [`requalify`], ask about a later commit with [`requalify_at`], and take the
//! replacement back with [`crate::ordered2::revert`].
mod boundary;
mod check;
mod contract;
mod fit;
mod gap;
mod panel;
#[cfg(feature = "sqlite")]
mod publish;
mod receipt;
mod resources;
mod standing;
mod stored;
mod take_up;
mod tolerant;
mod trial;
mod verdict;

pub use boundary::{between, boundary, Boundary, Connection, Part};
pub use check::Check;
pub use contract::{Contract, Effort, Rules, Span, Version};
pub use fit::Misfit;
pub use gap::Gap;
pub use panel::{Behaviour, Panel, Point, Scope, Seen};
#[cfg(feature = "sqlite")]
pub use publish::{checks, receipts, substitute};
pub use receipt::Receipt;
pub use resources::resources;
pub use standing::{requalify_at, Displaced, Standing};
pub use take_up::NotTaken;
pub use tolerant::{Agreement, Comparison, Tolerant, Values};
pub use trial::{requalify, trial, Proposal, Refusal, Requalified, Side, Trial};
pub use verdict::{Objective, Terms, Verdict};
