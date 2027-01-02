//! Versioned graph storage. **The format on disk is experimental.**
//!
//! A later release can write other bytes, and the API can change before 1.0.
//! `docs/ordered2.md` has the design and what is guaranteed.
//!
//! A [`Commit`] is a publication. It names its parents, the changes applied and
//! a graph state. A state is the root of four canonical maps, so equal graphs
//! have equal state identities whatever edits produced them. The commit
//! identity still differs. Equal states never imply equal history, and equal
//! outputs never imply equal future computation.
//!
//! Modules depend downwards only:
//!
//! | Layer | Modules |
//! |---|---|
//! | Histories | `merge`, `history`, `audit`, `load`, `repository` |
//! | Graph | `commit`, `apply`, `diff`, `view`, `visit`, `assemble`, `edit`, `header`, `schema` |
//! | Declarations | `edge`, `record` |
//! | Storage | `tree`, `store`, `outside`, `segment`, `failure`, `place`, `wire` |
pub mod analysis;
mod apply;
mod assemble;
mod audit;
mod commit;
#[cfg(any(test, feature = "dense"))]
mod dense;
mod diff;
mod edge;
pub(crate) mod edit;
mod failure;
pub(crate) mod header;
mod history;
mod load;
mod merge;
pub(crate) mod outside;
#[cfg(feature = "sqlite")]
pub(crate) mod place;
mod record;
#[cfg(feature = "sqlite")]
mod repository;
mod schema;
mod segment;
#[cfg(feature = "dense")]
mod spill;
pub(crate) mod store;
#[cfg(feature = "sqlite")]
pub(crate) mod sum;
pub(crate) mod tree;
mod view;
mod visit;
pub(crate) mod wire;

pub use audit::{audit, verify_history};
pub use commit::{commit, Commit};
#[cfg(feature = "dense")]
#[doc(hidden)]
pub use dense::lab as dense_lab;
#[cfg(feature = "compute")]
pub(crate) use diff::diff_within;
pub use diff::{diff, Change, Diff};
pub use edge::{EdgeDecl, Incoming, Outgoing};
pub use edit::Edit;
#[cfg(feature = "sqlite")]
pub use failure::Damage;
pub use failure::Failure;
pub use history::{compact, compact_to};
#[cfg(feature = "dense")]
pub use load::Piece;
pub use load::{load, Declared};
#[cfg(feature = "compute")]
pub(crate) use merge::revert_if_there;
pub use merge::{merge, revert, Conflict, Merged};
#[cfg(feature = "compute")]
pub(crate) use record::Checked;
pub use record::{Body, Record, Value};
#[cfg(feature = "dense")]
pub use repository::DamagedBlock;
#[cfg(all(feature = "compute", feature = "sqlite"))]
pub(crate) use repository::{heads, pages, seal, seen, sessions, soundness};
#[cfg(feature = "sqlite")]
pub use repository::{Durability, Note, Pack, Recognised, Recovered, Repository, UnfitCheckpoint};
#[cfg(feature = "dense")]
pub use schema::Derived;
#[cfg(feature = "query")]
pub(crate) use schema::{node_key, slot_key, use_key, Map};
pub use segment::{Segment, Verify};
pub use store::Store;
#[cfg(feature = "compute")]
pub(crate) use store::{ByPin, Prefix};
pub use view::{Graph, Occurrence, Row, Rows};
#[cfg(any(feature = "compute", feature = "query"))]
pub(crate) use view::{Lookups, Maps};
pub use visit::Visited;
