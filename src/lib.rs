//! Ordered expansion over a caller's pinned computational graph.
//!
//! A provider selects and scores the outgoing uses of one occurrence in
//! declaration order. A hop can itself be a reference carrying a source,
//! version and slot. Never collapse repeated uses by destination or weight.
//!
//! See the `circuit` example for a non-language
//! application. The library does not select an operation or decide eligibility.
//!
//! The features `ordered2` and `compute` add versioned graphs, incremental
//! computation, saved sessions, checkpoints and recovery. Their API can change
//! before 1.0, and the format on disk is experimental.
#![forbid(unsafe_code)]
#![deny(missing_docs)]

// Learners that the tests in `tests` share with those in here name the crate.
#[cfg(test)]
extern crate self as knotrail;

/// An admitted row. All storage errors must be reported while obtaining the
/// row. After admission, iteration is total. A missing row is not an empty row.
/// The hop identifies the actual use. It may borrow an immutable backing view.
pub trait ScoredRow<H: Copy> {
    /// Yield every eligible hop with its exact score in traversal order.
    fn scored<'a>(&'a self) -> impl Iterator<Item = (H, f64)> + 'a
    where
        H: 'a;
}

impl<H: Copy, R: AsRef<[(H, f64)]>> ScoredRow<H> for R {
    fn scored<'a>(&'a self) -> impl Iterator<Item = (H, f64)> + 'a
    where
        H: 'a,
    {
        self.as_ref().iter().copied()
    }
}

/// Visit direct contributions and optionally the second hop of each one.
///
/// The provider must pin a single immutable scope and validate each requested
/// occurrence, including starts. It owns row charges, numeric validation and
/// cancellation before fetching. The observer owns output eligibility and
/// retained support. A failing observer prevents any subsequent fetch.
/// Discard partial output on either error. At most two rows are held by
/// expansion. A provider may retain its own index or validated row cache.
///
/// For first weight a and second weight b the second contribution is
/// `(factor * a) * b` in that order. There is no sorting or aggregation.
///
/// ```
/// let rows = [vec![(1usize, 0.5)], vec![(2, 0.25)], vec![]];
/// let mut seen = vec![];
/// knotrail::visit(&[0], Some(0.5), |i| rows.get(i).ok_or("unknown"),
///     |id| id, |_, first, second, weight| {
///         seen.push((second.unwrap_or(first), weight));
///         Ok(())
///     }).unwrap();
/// assert_eq!(seen, [(1, 0.5), (2, 0.0625)]);
/// ```
pub fn visit<N: Copy, H: Copy, R: ScoredRow<H>, E>(
    starts: &[N],
    second: Option<f64>,
    mut row: impl FnMut(N) -> Result<R, E>,
    destination: impl Fn(H) -> N,
    mut observe: impl FnMut(N, H, Option<H>, f64) -> Result<(), E>,
) -> Result<(), E> {
    for &start in starts {
        for (first, a) in row(start)?.scored() {
            observe(start, first, None, a)?;
            if let Some(factor) = second {
                for (next, b) in row(destination(first))?.scored() {
                    observe(start, first, Some(next), factor * a * b)?;
                }
            }
        }
    }
    Ok(())
}

mod basic;
#[cfg(feature = "digest")]
pub use basic::pin;
#[cfg(feature = "ordered2")]
pub(crate) use basic::Hex;
pub use basic::{Error, Id, Pin};

#[cfg(feature = "sqlite")]
mod database;
#[cfg(feature = "sqlite")]
mod read_only;

#[cfg(feature = "ordered2")]
pub mod ordered2;

#[cfg(feature = "compute")]
pub mod compute;

#[cfg(feature = "query")]
mod query;
#[cfg(feature = "query")]
pub use query::{Answer, Filter, Found, Limits, Output, Query, Unanswered};
pub mod acyclic;
pub mod attributes;
pub mod chain;
pub mod compact;
#[cfg(feature = "query")]
pub mod cypher;
mod holders;
pub mod identity;
mod incident;
pub mod linked;
pub mod names;
mod outgoing;
mod owners;
pub mod postings;
pub mod rows;
#[cfg(feature = "compute")]
pub mod substitution;
pub mod undo;
pub mod walk;
