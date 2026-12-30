use crate::{check, Result};
use serde::Serialize;
use std::collections::BTreeSet;
use std::ops::{AddAssign, SubAssign};

/// Matched observations, with larger values preferred. Absence is never a zero.
#[derive(Debug, Default, PartialEq, Serialize)]
pub struct Matched<T = i128> {
    /// Cases scored in both arms.
    pub scored_pairs: usize,
    /// Strictly better paired cases.
    pub improved: usize,
    /// Strictly worse paired cases.
    pub degraded: usize,
    /// Equal paired scores.
    pub equal: usize,
    /// Sum of positive changes.
    pub gross_gain: T,
    /// Absolute sum of negative changes.
    pub gross_loss: T,
    /// Signed sum of changes, candidate minus control.
    pub net: T,
    /// Only the candidate supplied a score.
    pub gained_coverage: usize,
    /// Only the control supplied a score.
    pub lost_coverage: usize,
    /// Neither arm supplied a score.
    pub both_absent: usize,
}

/// Compare integer scores in exact, unique case order. No sorting or imputation.
pub fn qualify(
    control: &[(String, Option<i64>)],
    candidate: &[(String, Option<i64>)],
) -> Result<Matched> {
    account(control, candidate, |a, b| Ok(i128::from(b) - i128::from(a)))
}

/// Compare finite real scores in exact, unique case order. Negate costs first.
/// Reject invalid values even on cases missing from the opposite arm.
pub fn qualify_scores(
    control: &[(String, Option<f64>)],
    candidate: &[(String, Option<f64>)],
) -> Result<Matched<f64>> {
    check(
        control
            .iter()
            .chain(candidate)
            .all(|(_, x)| x.is_none_or(f64::is_finite)),
        "non-finite score",
    )?;
    let m = account(control, candidate, |a, b| Ok(b - a))?;
    check(
        m.gross_gain.is_finite() && m.gross_loss.is_finite() && m.net.is_finite(),
        "score overflow",
    )?;
    Ok(m)
}

fn account<S: Copy, T: Default + PartialOrd + AddAssign + SubAssign + Copy>(
    a: &[(String, Option<S>)],
    b: &[(String, Option<S>)],
    delta: impl Fn(S, S) -> Result<T>,
) -> Result<Matched<T>> {
    check(!a.is_empty() && a.len() == b.len(), "missing outcomes")?;
    let mut ids = BTreeSet::new();
    let mut m = Matched::default();
    for ((id, x), (other, y)) in a.iter().zip(b) {
        check(
            !id.trim().is_empty() && id == other && ids.insert(id),
            "mismatched or duplicate case",
        )?;
        match (x, y) {
            (None, None) => m.both_absent += 1,
            (None, Some(_)) => m.gained_coverage += 1,
            (Some(_), None) => m.lost_coverage += 1,
            (Some(a), Some(b)) => {
                m.scored_pairs += 1;
                let d = delta(*a, *b)?;
                m.net += d;
                if d > T::default() {
                    m.improved += 1;
                    m.gross_gain += d;
                } else if d < T::default() {
                    m.degraded += 1;
                    m.gross_loss -= d;
                } else {
                    m.equal += 1;
                }
            }
        }
    }
    Ok(m)
}
