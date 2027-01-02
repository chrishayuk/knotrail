//! Knotrail for programs outside Rust.
//!
//! There are two C functions, [`knotrail_call`] and [`knotrail_free`], and one
//! function that the host supplies to run operations. Every request and reply
//! is one JSON object. Bytes, digests and the bits of floats are lower-case hex,
//! so nothing is rounded. What each request means is in `docs/bindings.md`.
//!
//! | Layer | Modules |
//! |---|---|
//! | Raw pointers, and nothing else | `boundary` |
//! | What a request does | `requests`, `stores`, `sessions`, `trials` |
//! | The host's operations | `operations` |
//! | What crosses, and how | `wire`, `refused`, `handles` |
//! | What a session may use | `bounds` |
#![deny(unsafe_code)]
#![deny(missing_docs)]
mod boundary;
mod bounds;
mod handles;
mod operations;
mod refused;
mod requests;
mod sessions;
mod stores;
mod trials;
mod wire;

pub use boundary::{knotrail_call, knotrail_free, Bytes, Callback};
