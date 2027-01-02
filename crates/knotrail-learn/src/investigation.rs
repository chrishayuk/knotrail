//! Finite competing explanations, scoped to an immutable candidate panel.
//!
//! Produces measurable distinctions and costs. Query selection is consumer-owned.
//! Rebuild the index if the revision, rows, offers or observation contract changes.
use crate::{check, Failure, Result};
use knotrail::Pin;
use std::collections::BTreeMap;

/// A response table bound to an immutable panel, with stable zero-based row IDs.
pub struct Index {
    panel: Pin,
    groups: Vec<BTreeMap<i64, Vec<u64>>>,
    costs: Vec<Option<u32>>,
    n: usize,
}
/// Surviving explanations conditional on reported evidence.
pub struct Investigation<'a> {
    index: &'a Index,
    bits: Vec<u64>,
    observations: usize,
    remaining: u64,
}
/// Outcome of an evidence audit relative to the available vocabulary.
#[derive(Debug, PartialEq, Eq)]
pub enum Knowledge {
    /// One supported candidate remains.
    Established,
    /// Multiple supported candidates can be distinguished by a permitted probe.
    Provisional,
    /// No evidence, or no permitted probe distinguishes surviving identities.
    Underdetermined,
    /// Every supplied explanation was eliminated.
    Contradicted,
}
/// A probe capable of distinguishing live candidates, even if unaffordable.
#[derive(Debug, PartialEq, Eq)]
pub struct Distinction {
    /// Zero-based column.
    pub probe: usize,
    /// Supplied nonzero price.
    pub cost: u32,
    /// Unordered candidate pairs predicting different results.
    pub pairs: u64,
}

impl Index {
    /// Build a bounded in-memory research index. None denotes unavailable.
    /// A panel pin must identify the ordered table, contract and prices.
    pub fn new(panel: Pin, rows: &[Vec<i64>], costs: &[Option<u32>]) -> Result<Self> {
        let n = rows.len();
        check(
            (1..=4096).contains(&n)
                && (1..=2048).contains(&costs.len())
                && rows.iter().all(|r| r.len() == costs.len()),
            "panel dimensions",
        )?;
        check(!costs.contains(&Some(0)), "zero price")?;
        let mut groups = vec![BTreeMap::new(); costs.len()];
        let words = n.div_ceil(64);
        let mut allocated = 0;
        for (i, row) in rows.iter().enumerate() {
            for (col, &v) in groups.iter_mut().zip(row) {
                let mask = col.entry(v).or_insert_with(|| {
                    allocated += words;
                    vec![0u64; words]
                });
                check(allocated <= 8_388_608, "index capacity")?;
                mask[i / 64] |= 1 << (i % 64);
            }
        }
        Ok(Self {
            panel,
            groups,
            costs: costs.to_vec(),
            n,
        })
    }
    /// Bind prior evidence for free. Further investigations consume budget.
    pub fn start(
        &self,
        panel: Pin,
        known: &[(usize, i64)],
        budget: u64,
    ) -> Result<Investigation<'_>> {
        check(panel == self.panel, "stale evidence")?;
        let mut bits = vec![u64::MAX; self.n.div_ceil(64)];
        if !self.n.is_multiple_of(64) {
            *bits.last_mut().unwrap() = u64::MAX >> (64 - self.n % 64)
        }
        let mut run = Investigation {
            index: self,
            bits,
            observations: 0,
            remaining: budget,
        };
        for &(q, v) in known {
            run.apply(q, v)?
        }
        Ok(run)
    }
}
impl Investigation<'_> {
    fn apply(&mut self, q: usize, y: i64) -> Result<()> {
        match self
            .index
            .groups
            .get(q)
            .ok_or_else(|| Failure::Invalid("probe".into()))?
            .get(&y)
        {
            Some(mask) => {
                for (b, keep) in self.bits.iter_mut().zip(mask) {
                    *b &= *keep
                }
            }
            None => self.bits.fill(0),
        }
        self.observations += 1;
        Ok(())
    }
    /// Charge one allowed probe, including independent challenges to agreement.
    pub fn observe(&mut self, panel: Pin, q: usize, y: i64) -> Result<()> {
        check(panel == self.index.panel, "stale observation")?;
        let c = self
            .index
            .costs
            .get(q)
            .copied()
            .flatten()
            .ok_or_else(|| Failure::Invalid("unavailable probe".into()))? as u64;
        check(c <= self.remaining, "insufficient budget")?;
        self.apply(q, y)?;
        self.remaining -= c;
        Ok(())
    }
    /// Unspent units.
    pub fn remaining(&self) -> u64 {
        self.remaining
    }
    /// Live candidate identities in original order.
    pub fn survivors(&self) -> impl Iterator<Item = usize> + '_ {
        (0..self.index.n).filter(|i| self.bits[i / 64] >> (i % 64) & 1 != 0)
    }
    fn count(&self, mask: &[u64]) -> u64 {
        mask.iter()
            .zip(&self.bits)
            .map(|(a, b)| (a & b).count_ones() as u64)
            .sum()
    }
    /// A supported unanimous output, which does not imply unique identity.
    pub fn agreement(&self, q: usize) -> Result<Option<i64>> {
        let col = self
            .index
            .groups
            .get(q)
            .ok_or_else(|| Failure::Invalid("probe".into()))?;
        let mut supported = col.iter().filter(|(_, m)| self.count(m) > 0);
        let v = supported.next().map(|(v, _)| *v);
        Ok(if self.observations != 0 && supported.next().is_none() {
            v
        } else {
            None
        })
    }
    /// All permitted distinctions in column order, independent of remaining budget.
    pub fn distinctions(&self) -> impl Iterator<Item = Distinction> + '_ {
        let n: u64 = self.bits.iter().map(|b| b.count_ones() as u64).sum();
        self.index
            .groups
            .iter()
            .zip(&self.index.costs)
            .enumerate()
            .filter_map(move |(probe, (col, &price))| {
                let cost = price?;
                let mut rest = n;
                let mut pairs = 0;
                for mask in col.values() {
                    let k = self.count(mask);
                    rest -= k;
                    pairs += k * rest;
                    if rest == 0 {
                        break;
                    }
                }
                (pairs > 0).then_some(Distinction { probe, cost, pairs })
            })
    }
    /// Candidate-level state. Budget is independent of separability.
    pub fn knowledge(&self) -> Knowledge {
        match self.survivors().take(2).count() {
            0 => Knowledge::Contradicted,
            _ if self.observations == 0 => Knowledge::Underdetermined,
            1 => Knowledge::Established,
            _ if self.distinctions().next().is_some() => Knowledge::Provisional,
            _ => Knowledge::Underdetermined,
        }
    }
}
