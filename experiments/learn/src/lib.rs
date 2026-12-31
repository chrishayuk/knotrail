//! Experimental policies for independent parity trials. This package is never published.
//! Consumer history is authoritative. Rebuild each search from the same pinned decisions.
#![forbid(unsafe_code)]

use std::{collections::HashSet, hash::Hash};

/// One ordered trial with positive integer gains and first-wins ties.
/// A result nominates a private trial. It grants no discovery or execution rights.
pub struct PositiveSearch<Id> {
    prior: HashSet<Id>,
    result: Nomination<Id>,
}

/// Disjoint counts in filter order. Count only offers actually submitted.
#[derive(Debug, PartialEq, Eq)]
pub struct Nomination<Id> {
    /// First highest strictly positive gain among scored offers.
    pub best: Option<(Id, i64)>,
    /// Rejected before consulting decision history.
    pub ineligible: usize,
    /// Eligible but already tried in a previous decision.
    pub previously_tried: usize,
    /// Gain evaluations, including non-positive gains and ties.
    pub examined: usize,
}

impl<Id: Eq + Hash> PositiveSearch<Id> {
    /// Include both accepted and rejected IDs from this learning history.
    pub fn new(tried: impl IntoIterator<Item = Id>) -> Self {
        Self {
            prior: tried.into_iter().collect(),
            result: Nomination {
                best: None,
                ineligible: 0,
                previously_tried: 0,
                examined: 0,
            },
        }
    }

    /// Submit unique candidates in producer order. Counts are per offer.
    /// Unselected offers are not trials and remain eligible in the next search.
    pub fn offer(&mut self, id: Id, eligible: bool, gain: impl FnOnce() -> i64) {
        let r = &mut self.result;
        if !eligible {
            r.ineligible += 1;
        } else if self.prior.contains(&id) {
            r.previously_tried += 1;
        } else {
            r.examined += 1;
            let value = gain();
            if value > 0 && r.best.as_ref().is_none_or(|(_, best)| value > *best) {
                r.best = Some((id, value));
            }
        }
    }

    /// Return even empty searches so refusals still have work counts.
    pub fn finish(self) -> Nomination<Id> {
        self.result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rejection_and_eligibility_are_independent() {
        let (accepted, rejected) = (1, 2);
        let mut trial = PositiveSearch::new([accepted, rejected]);
        trial.offer(accepted, false, || panic!("ineligible"));
        trial.offer(rejected, true, || panic!("already tried"));
        trial.offer(3, true, || 0);
        trial.offer(4, true, || i64::MIN);
        assert_eq!(
            trial.finish(),
            Nomination {
                best: None,
                examined: 2,
                ineligible: 1,
                previously_tried: 1
            }
        );
    }

    #[test]
    fn enumerate_ordered_trials_against_an_independent_sort() {
        let gains = [-1, 0, 1, i64::MAX];
        for mask in 0..4096usize {
            let prior: Vec<_> = (0..3).filter(|i| mask & (1 << i) != 0).collect();
            let mut trial = PositiveSearch::new(prior.iter().copied());
            let mut candidates = vec![];
            for (rank, id) in [2, 0, 1].into_iter().enumerate() {
                let eligible = mask & (8 << id) != 0;
                let value = gains[(mask >> (6 + rank * 2)) & 3];
                trial.offer(id, eligible, || value);
                if eligible && !prior.contains(&id) {
                    candidates.push((id, value));
                }
            }
            candidates.sort_by_key(|(_, v)| std::cmp::Reverse(*v));
            let r = trial.finish();
            assert_eq!(r.examined + r.ineligible + r.previously_tried, 3);
            assert_eq!(r.examined, candidates.len());
            assert_eq!(r.best, candidates.into_iter().find(|(_, v)| *v > 0));
        }
    }
}
