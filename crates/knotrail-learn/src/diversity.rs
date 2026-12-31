//! Experimental comparisons of finite discovery catalogues.
//!
//! A match is an opportunity on a declared panel. It says nothing about
//! adoption, execution quality, substitutability or safe deletion.
use crate::{check, evidence::Definition, qualify, Matched, Result};
use std::collections::BTreeMap;

/// Reported authority for a reachable definition. Neither field implies the other.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Authority {
    /// Permission to execute in the named context, if recorded.
    pub execute: Option<bool>,
    /// A discovery grant with its own allowance. None means explicitly withheld.
    pub promotion: Option<u64>,
}

/// One measured catalogue for a fixed population and discovery protocol.
#[derive(Debug)]
pub struct Catalogue {
    /// Native root of the alternative under test.
    pub root: Definition,
    /// Identifies the ordered tasks and signature observation panel.
    pub population: String,
    /// Signature semantics, search protocol and ordering.
    pub protocol: String,
    /// Unit of the discovery allowances.
    pub unit: String,
    /// Available definitions in the root revision, including withheld ones.
    pub definitions: BTreeMap<Definition, Authority>,
    /// Distinct observed signatures. Repeated routes count once.
    pub signatures: usize,
    /// Ordered task IDs and exact matches. Missing differs from an observed miss.
    pub matches: Vec<(String, Option<bool>)>,
}

/// Cardinalities inferred from a declared exact union of two catalogues.
#[derive(Debug, PartialEq, Eq)]
pub struct Overlap {
    /// Total allowance for the separately measured union.
    pub budget: u64,
    /// Present only in the first.
    pub left_only: usize,
    /// Present in both.
    pub shared: usize,
    /// Present only in the second.
    pub right_only: usize,
}

/// Gross observations, without an optimisation or retention policy.
#[derive(Debug)]
pub struct Diversity {
    /// Total allowances in the supplied unit, in left and right order.
    pub budgets: [u64; 2],
    /// Ordered binary scores. Improved means a new match and degraded a lost one.
    pub tasks: Matched,
    /// Tasks matched by both catalogues, excluding equal misses.
    pub common_matches: usize,
    /// Unknown unless a separate exact union was supplied.
    pub overlap: Option<Overlap>,
}

impl Catalogue {
    fn budget(&self) -> Result<u64> {
        check(
            self.root.node != 0 && !self.definitions.is_empty(),
            "missing discovery context",
        )?;
        let mut total = 0u64;
        for (id, authority) in &self.definitions {
            check(
                id.revision == self.root.revision && id.node != 0,
                "definition outside root revision",
            )?;
            total = total
                .checked_add(authority.promotion.unwrap_or(0))
                .ok_or_else(|| crate::Failure::Invalid("allowance overflow".into()))?;
        }
        Ok(total)
    }
    fn scores(&self) -> Vec<(String, Option<i64>)> {
        self.matches
            .iter()
            .map(|(id, m)| (id.clone(), m.map(i64::from)))
            .collect()
    }
}

/// Compare two measured catalogues. Unequal budgets remain visible. A separate
/// union must preserve both sets of disjoint grants and their allowances, the
/// execution context, order, root and observed task union. The producer must
/// attest that it enumerated the exact union, without extra interactions.
/// Totals or fingerprints alone cannot identify shared signatures.
pub fn compare(
    left: &Catalogue,
    right: &Catalogue,
    union: Option<&Catalogue>,
) -> Result<Diversity> {
    for c in [left, right].into_iter().chain(union) {
        check(
            [&c.population, &c.protocol, &c.unit]
                .iter()
                .all(|s| !s.trim().is_empty())
                && c.population == left.population
                && c.unit == left.unit,
            "incompatible panel or budget unit",
        )?;
    }
    let budgets = [left.budget()?, right.budget()?];
    let tasks = qualify(&left.scores(), &right.scores())?;
    let common_matches = left
        .matches
        .iter()
        .zip(&right.matches)
        .filter(|((_, a), (_, b))| *a == Some(true) && *b == Some(true))
        .count();
    let overlap = if let Some(u) = union {
        let budget = u.budget()?;
        check(
            left.root == right.root
                && left.root == u.root
                && left.protocol == right.protocol
                && left.protocol == u.protocol
                && left.definitions.len() == right.definitions.len()
                && left.definitions.len() == u.definitions.len()
                && left.definitions.iter().all(|(id, l)| {
                    let (Some(r), Some(both)) = (right.definitions.get(id), u.definitions.get(id))
                    else {
                        return false;
                    };
                    l.execute == r.execute
                        && l.execute == both.execute
                        && !(l.promotion.is_some() && r.promotion.is_some())
                        && both.promotion == l.promotion.or(r.promotion)
                }),
            "union changed permissions, revision or protocol",
        )?;
        check(
            u.matches.len() == left.matches.len()
                && left.matches.iter().zip(&right.matches).zip(&u.matches).all(
                    |(((id, x), (_, y)), (key, z))| {
                        id == key && x.zip(*y).is_some_and(|(a, b)| *z == Some(a || b))
                    },
                ),
            "incomplete or inconsistent task union",
        )?;
        let (a, b, n) = (left.signatures, right.signatures, u.signatures);
        check(n >= a.max(b) && n - a <= b, "impossible signature counts")?;
        Some(Overlap {
            budget,
            left_only: n - b,
            shared: b - (n - a),
            right_only: n - a,
        })
    } else {
        None
    };
    Ok(Diversity {
        budgets,
        tasks,
        common_matches,
        overlap,
    })
}
