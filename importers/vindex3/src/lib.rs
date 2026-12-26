//! Import VINDEX3 containers into Knotrail without copying their weights.
//!
//! Experimental. [`Container::open`] reads the metadata and the segment
//! headers. [`Container::model`] gives what an `ordered2` graph needs, with each
//! tensor as a range of a segment that stays where it is. [`Container::verify`]
//! reads every byte and compares it with the declared digests.
//!
//! Ordinary VINDEX3 files describe an architecture and list tensors. They
//! declare no operations, so they become a catalogue. Operations come only from
//! the experimental `tensor-rows/1` declaration. This crate never derives them
//! from an architecture or from the name of a tensor.
//!
//! The files must not change while they are used, and links inside a container
//! are followed. Matching digests show that the container agrees with itself.
//! They do not show who made it.
#![forbid(unsafe_code)]
#![deny(missing_docs)]
mod container;
mod program;
mod refusal;
mod schema;
mod segment;

pub use container::Container;
pub use refusal::Refusal;

/// Name of the format in the graph.
pub const FORMAT: &str = "vindex3";
