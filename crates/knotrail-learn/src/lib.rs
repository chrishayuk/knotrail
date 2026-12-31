#![doc = include_str!("../README.md")]

//! Controlled experiments on discovery eligibility.
//!
//! A [Subject] owns the computations, evidence and assessment. [compare] checks
//! a single omission and independently repeats both histories. Use [qualify]
//! or [qualify_scores] for already observed, ordered populations.
//! No storage, discovery policy or acceptance threshold is supplied.
#![forbid(unsafe_code)]
#![deny(missing_docs)]

mod experiment;
mod measurement;
pub mod replay;

pub use experiment::{compare, Comparison, Lesson, Observation, Plan, Step, Subject, Trace};
pub use measurement::{qualify, qualify_scores, Matched};

/// A rejected experiment never yields a successful comparison.
#[derive(Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Failure {
    /// A required operation is unavailable.
    Unsupported(String),
    /// A plan, observation, transition or replay violated the contract.
    Invalid(String),
    /// There was no exposure to the proposed intervention.
    Inconclusive(String),
}
impl std::fmt::Display for Failure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let (kind, message) = match self {
            Self::Unsupported(m) => ("unsupported", m),
            Self::Invalid(m) => ("invalid", m),
            Self::Inconclusive(m) => ("inconclusive", m),
        };
        write!(f, "{kind} experiment ({message})")
    }
}
impl std::error::Error for Failure {}

/// A fallible adapter operation or comparison.
pub type Result<T> = std::result::Result<T, Failure>;

fn check(ok: bool, reason: &str) -> Result<()> {
    if ok {
        Ok(())
    } else {
        Err(Failure::Invalid(reason.into()))
    }
}

pub mod evidence;
pub mod investigation;

pub mod diversity;

pub mod history;
