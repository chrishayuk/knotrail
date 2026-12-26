//! The contract between importers and whatever runs an imported graph.
//!
//! Experimental. An importer reads one external format and fills in a
//! [`Model`]. This crate turns that into edits for an `ordered2` graph and
//! reads such graphs back. It knows no format, no architecture and no operation.
//!
//! What an import is worth depends on what has been shown about it:
//!
//! | Stage | Means | Shown by |
//! |---|---|---|
//! | Catalogue | Numerical resources are listed | [`Imported::open`] finds no program |
//! | Declared | Operations and their ordered dependencies are stated too | [`Imported::program`] |
//! | Executable | A provider accepts the numerical contract and every operation | [`Executable::new`] |
//! | Qualified | A run on that provider gave the expected results, bit for bit | [`Executable::qualify`] |
//!
//! Each stage is a type that only its check can create, so a catalogue cannot
//! pass for something that runs. Running uses [`knotrail::compute`] as it is.
#![forbid(unsafe_code)]
#![deny(missing_docs)]
mod executable;
mod identity;
mod imported;
mod model;
pub mod names;

pub use executable::{Executable, Mismatch, Provider, Qualified, Tick, Unfit};
pub use identity::{segment_id, tensor_id, PROGRAM, SOURCE};
pub use imported::{uints, Imported, Part, Program, SegmentAt, TensorAt};
pub use model::{Attribute, Attributes, Defect, Model, Operation, Segment, Steps, Tensor};
