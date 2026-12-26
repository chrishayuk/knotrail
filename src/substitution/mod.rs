//! Experimental. Replace part of a graph, but only with evidence.
//!
//! Name a region, propose edits to it and supply a [`Contract`]. Knotrail
//! checks that the replacement [fits](Misfit), shows both versions to the
//! contract and keeps what it saw in a [`Receipt`]. The contract decides whether
//! the replacement is acceptable. [`Panel`] is a ready-made one that runs both
//! versions on the same observations.
//!
//! **Acceptance covers what the contract looked at and nothing else.** A
//! replacement that agrees today can differ after the next observation. Apply a
//! stricter contract later with [`requalify`], and take the replacement back
//! with [`crate::ordered2::revert`].
mod boundary;
mod contract;
mod fit;
mod panel;
#[cfg(feature = "sqlite")]
mod publish;
mod receipt;
mod resources;
mod trial;

pub use boundary::{between, boundary, Boundary, Connection, Part};
pub use contract::Contract;
pub use fit::Misfit;
pub use panel::{Behaviour, Panel, Point, Scope, Seen};
#[cfg(feature = "sqlite")]
pub use publish::{receipts, substitute};
pub use receipt::Receipt;
pub use resources::resources;
pub use trial::{requalify, trial, Proposal, Refusal, Requalified, Side, Trial};
