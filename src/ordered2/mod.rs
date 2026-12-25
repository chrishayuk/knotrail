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
//! | Histories | `merge`, `history`, `audit`, `convert`, `repository` |
//! | Graph | `commit`, `apply`, `diff`, `view`, `assemble`, `edit`, `header`, `schema` |
//! | Declarations | `edge`, `record` |
//! | Storage | `tree`, `store`, `segment`, `wire` |
mod apply;
mod assemble;
mod audit;
mod commit;
mod convert;
mod diff;
mod edge;
mod edit;
mod header;
mod history;
mod merge;
mod record;
#[cfg(feature = "sqlite")]
mod repository;
mod schema;
mod segment;
mod store;
mod tree;
mod view;
mod wire;

pub use audit::{audit, verify_history};
pub use commit::{commit, Commit};
pub use convert::{export, import};
pub use diff::{diff, Change, Diff};
pub use edge::{EdgeDecl, Incoming, Outgoing};
pub use edit::Edit;
pub use history::compact;
pub use merge::{merge, Conflict, Merged};
pub use record::{Body, Record, Value};
#[cfg(feature = "sqlite")]
pub use repository::Repository;
pub use segment::{Segment, Verify};
pub use store::Store;
pub use view::{Graph, Occurrence, Row};
