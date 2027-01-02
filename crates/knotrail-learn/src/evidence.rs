//! Acquisition authority and qualification relative to named evidence groups.
//!
//! Each group must identify a shared origin across revisions, folds, seats
//! and descendants. Consumers declare all relevant upstream acquisitions.
//! Absence of a known overlap alone cannot certify independence.
use crate::{check, Failure, Result};
use knotrail::{ordered2::Graph, Id, Pin};
use std::collections::{BTreeMap, BTreeSet};

/// Independent authority for one definition in one revision.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Permissions {
    /// May run in the current execution contract.
    pub execute: bool,
    /// May be offered to future discovery.
    pub promote: bool,
}

/// A definition in an exact Core commit, distinct from a use at an input port.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Definition {
    /// Native commit identity.
    pub revision: Pin,
    /// Node identifier within the specified commit.
    pub node: Id,
}
impl Definition {
    /// Bind only an existing definition. Consumers interpret its operation.
    pub fn at(graph: &Graph<'_>, node: Id) -> Result<Self> {
        graph
            .get(node)
            .map_err(|_| Failure::Invalid("absent definition".into()))?;
        Ok(Self {
            revision: graph.commit(),
            node,
        })
    }
}

/// An explicitly reported acquisition. Keep execution edges in Core.
#[derive(Clone, Debug)]
pub struct Acquisition {
    /// Direct lesson origins, including calibration and selection evidence.
    pub origins: BTreeSet<String>,
    /// Ordered acquired ingredients including fitted continuation policies.
    pub parents: Vec<Definition>,
    /// Whether the origin and parent lists are complete for this assessment.
    pub complete: bool,
}

/// Evidence separation relative to the supplied lineage and origin namespace.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Independence {
    /// All reachable inputs declared complete and disjoint.
    DeclaredDisjoint,
    /// At least one acquisition used these evaluation groups.
    Overlap(BTreeSet<String>),
    /// Missing origins, parents or declarations prevent a determination.
    Unknown,
}

/// Check the transitive acquisition history, including upstream policy fitting.
/// A known overlap takes precedence over unknown coverage. Cycles are invalid.
pub fn independence(
    history: &BTreeMap<Definition, Acquisition>,
    subject: Definition,
    assessment: &BTreeSet<String>,
) -> Result<Independence> {
    check(
        assessment.iter().all(|s| !s.trim().is_empty()),
        "blank assessment group",
    )?;
    let mut pending = vec![(subject, false)];
    let mut active = BTreeSet::new();
    let mut visited = BTreeSet::new();
    let mut shared = BTreeSet::new();
    let mut complete = !assessment.is_empty();
    while let Some((id, exit)) = pending.pop() {
        if exit {
            active.remove(&id);
            visited.insert(id);
            continue;
        }
        if visited.contains(&id) {
            continue;
        }
        let Some(record) = history.get(&id) else {
            complete = false;
            continue;
        };
        check(active.insert(id), "cyclic acquisition history")?;
        check(
            record.origins.iter().all(|s| !s.trim().is_empty()),
            "blank acquisition group",
        )?;
        complete &= record.complete && (!record.origins.is_empty() || !record.parents.is_empty());
        shared.extend(record.origins.intersection(assessment).cloned());
        pending.push((id, true));
        pending.extend(record.parents.iter().rev().map(|&parent| (parent, false)));
    }
    Ok(if !shared.is_empty() {
        Independence::Overlap(shared)
    } else if complete {
        Independence::DeclaredDisjoint
    } else {
        Independence::Unknown
    })
}

/// One paired observation, including non-use, unchanged answers and missing outcomes.
/// Outcomes are signed differences against the same declared incumbent.
#[derive(Clone, Debug)]
pub struct Consequence {
    /// Ordered occurrence within the evaluation population.
    pub event: String,
    /// Evidence origin for the independence audit.
    pub group: String,
    /// Whether use was allowed in this episode.
    pub granted: bool,
    /// Whether the permitted computation actually ran.
    pub invoked: bool,
    /// Whether the assessed behaviour differed, if observed.
    pub changed: Option<bool>,
    /// Measured first-step benefit, if available.
    pub immediate: Option<f64>,
    /// Measured benefit through the declared continuation, if available.
    pub subsequent: Option<f64>,
}

/// A pinned comparison scope. Policy identities include the permission schedules.
#[derive(Clone, Debug)]
pub struct Contract {
    /// Computation, including its commit.
    pub subject: Definition,
    /// Baseline identity.
    pub incumbent: String,
    /// Consumer-defined score and horizon.
    pub objective: String,
    /// Fixed prefix, self-feedback or other pinned continuation.
    pub continuation: String,
    /// Population identity, including ordering.
    pub population: String,
    /// Standing execution and discovery permissions for this comparison.
    pub permissions: Permissions,
}

/// Summary preserving separate denominators and signs.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Benefits {
    /// Strict positive differences.
    pub gains: usize,
    /// Strict negative differences.
    pub losses: usize,
    /// Measured ties.
    pub ties: usize,
    /// Unmeasured differences.
    pub missing: usize,
    /// Sum of positive differences.
    pub gross_gain: f64,
    /// Magnitude of negative differences.
    pub gross_loss: f64,
}
impl Benefits {
    fn push(&mut self, v: Option<f64>) -> Result<()> {
        match v {
            None => self.missing += 1,
            Some(x) if !x.is_finite() => return Err(Failure::Invalid("invalid benefit".into())),
            Some(x) if x > 0. => {
                self.gains += 1;
                self.gross_gain += x;
            }
            Some(x) if x < 0. => {
                self.losses += 1;
                self.gross_loss -= x;
            }
            _ => self.ties += 1,
        }
        check(
            self.gross_gain.is_finite() && self.gross_loss.is_finite(),
            "benefit overflow",
        )
    }
}

/// A descriptive assessment, never a deployment decision.
#[derive(Debug)]
pub struct Assessment {
    /// Scope of these measurements.
    pub contract: Contract,
    /// Dependence on acquisition evidence.
    pub independence: Independence,
    /// All cases, including cases where use was withheld.
    pub cases: usize,
    /// Cases with a grant.
    pub granted: usize,
    /// Cases with at least one actual invocation.
    pub invoked: usize,
    /// Cases with an observed behavioural change.
    pub changed: usize,
    /// Cases without behavioural comparison.
    pub unknown_change: usize,
    /// First-step utility.
    pub immediate: Benefits,
    /// Continuation utility.
    pub subsequent: Benefits,
}

/// Assess aligned receipts against the ordered population supplied before scoring.
/// An unchanged immediate output may still have a different continuation.
pub fn assess(
    contract: Contract,
    history: &BTreeMap<Definition, Acquisition>,
    expected: &[String],
    rows: &[Consequence],
) -> Result<Assessment> {
    check(
        [
            &contract.incumbent,
            &contract.objective,
            &contract.continuation,
            &contract.population,
        ]
        .iter()
        .all(|x| !x.trim().is_empty()),
        "missing scope",
    )?;
    check(
        !expected.is_empty() && expected.len() == rows.len(),
        "population coverage",
    )?;
    let mut seen = BTreeSet::new();
    let mut groups = BTreeSet::new();
    let mut immediate = Benefits::default();
    let mut subsequent = Benefits::default();
    for (key, row) in expected.iter().zip(rows) {
        check(
            !key.trim().is_empty() && key == &row.event && seen.insert(key),
            "event identity or ordering",
        )?;
        check(
            !row.granted || contract.permissions.execute,
            "execution denied",
        )?;
        check(!row.invoked || row.granted, "unpermitted invocation")?;
        groups.insert(row.group.clone());
        immediate.push(row.immediate)?;
        subsequent.push(row.subsequent)?;
    }
    Ok(Assessment {
        independence: independence(history, contract.subject, &groups)?,
        contract,
        cases: rows.len(),
        granted: rows.iter().filter(|r| r.granted).count(),
        invoked: rows.iter().filter(|r| r.invoked).count(),
        changed: rows.iter().filter(|r| r.changed == Some(true)).count(),
        unknown_change: rows.iter().filter(|r| r.changed.is_none()).count(),
        immediate,
        subsequent,
    })
}
