//! Experimental versioned graph storage. **The bytes will change.**
//!
//! Do not use this profile for data that must survive an upgrade. It exists to
//! test the design in `docs/ordered2.md`. The `ordered1` snapshot profile and
//! its journal are unaffected.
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
//! | Histories | `merge`, `history`, `audit`, `migrate`, `convert`, `load`, `repository` |
//! | Graph | `commit`, `apply`, `diff`, `view`, `assemble`, `edit`, `header`, `schema` |
//! | Declarations | `edge`, `record` |
//! | Storage | `tree`, `store`, `outside`, `segment`, `failure`, `place`, `wire` |
pub mod analysis;
mod apply;
mod assemble;
mod audit;
mod commit;
#[cfg(feature = "snapshot")]
mod convert;
mod diff;
mod edge;
pub(crate) mod edit;
mod failure;
mod header;
mod history;
mod load;
mod merge;
#[cfg(feature = "snapshot")]
mod migrate;
pub(crate) mod outside;
#[cfg(feature = "sqlite")]
pub(crate) mod place;
mod record;
#[cfg(feature = "sqlite")]
mod repository;
mod schema;
mod segment;
pub(crate) mod store;
#[cfg(feature = "sqlite")]
pub(crate) mod sum;
pub(crate) mod tree;
mod view;
pub(crate) mod wire;

pub use audit::{audit, verify_history};
pub use commit::{commit, Commit};
#[cfg(feature = "snapshot")]
pub use convert::{export, import};
#[cfg(feature = "compute")]
pub(crate) use diff::diff_within;
pub use diff::{diff, Change, Diff};
pub use edge::{EdgeDecl, Incoming, Outgoing};
pub use edit::Edit;
#[cfg(feature = "sqlite")]
pub use failure::Damage;
pub use failure::Failure;
pub use history::{compact, compact_to};
pub use load::{load, Declared};
pub use merge::{merge, revert, Conflict, Merged};
#[cfg(feature = "snapshot")]
pub use migrate::Migration;
pub use record::{Body, Record, Value};
#[cfg(all(feature = "compute", feature = "sqlite"))]
pub(crate) use repository::{seal, sessions};
#[cfg(feature = "sqlite")]
pub use repository::{Durability, Note, Pack, Recognised, Repository};
#[cfg(feature = "query")]
pub(crate) use schema::{node_key, slot_key, use_key, Map};
pub use segment::{Segment, Verify};
pub use store::Store;
pub use view::{Graph, Occurrence, Row, Rows};
#[cfg(any(feature = "compute", feature = "query"))]
pub(crate) use view::{Lookups, Maps};
