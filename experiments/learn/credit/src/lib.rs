//! Matched contrasts, deliberately separate from consumer policy and persistence.
#![forbid(unsafe_code)]

use knotrail_learn::{qualify_scores, Failure, Matched, Result};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// Fingerprint of an experiment record, not a Core commit.
pub fn digest(data: &[u8]) -> String {
    knotrail::pin(data)
        .iter()
        .map(|x| format!("{x:02x}"))
        .collect()
}
fn id(value: &impl Serialize) -> String {
    digest(&serde_json::to_vec(value).expect("record is serializable"))
}
fn valid_pin(s: &str) -> bool {
    s.len() == 64
        && s.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}
fn require(ok: bool, msg: &str) -> Result<()> {
    if ok {
        Ok(())
    } else {
        Err(Failure::Invalid(msg.into()))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Arm {
    Enabled,
    Base,
    Withheld,
    Shuffled,
    Rival,
    Once,
    Repeat,
    Denied,
    Offered,
    Reference,
    Alternative,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Plan {
    pub protocol: String,
    pub producer: String,
    pub consumer: String,
    pub use_id: String,
    pub origin_pin: String,
    pub evidence_pin: String,
    pub budget: String,
    pub seed: Option<u64>,
    pub unit: String,
    pub assumptions: String,
    pub cases: Vec<String>,
    /// Each condition is bound to a versioned rule, policy or intervention.
    pub interventions: BTreeMap<Arm, String>,
}

impl Plan {
    pub fn pin(&self) -> Result<String> {
        let mut ids = BTreeSet::new();
        require(
            !self.cases.is_empty()
                && self
                    .cases
                    .iter()
                    .all(|s| !s.trim().is_empty() && ids.insert(s)),
            "invalid case identities",
        )?;
        require(
            [
                &self.protocol,
                &self.producer,
                &self.consumer,
                &self.use_id,
                &self.budget,
                &self.unit,
                &self.assumptions,
            ]
            .iter()
            .all(|s| !s.trim().is_empty()),
            "empty scope",
        )?;
        require(
            valid_pin(&self.origin_pin)
                && valid_pin(&self.evidence_pin)
                && self.interventions.len() >= 2
                && self.interventions.values().all(|p| valid_pin(p)),
            "malformed identity",
        )?;
        Ok(id(self))
    }
}

pub type Row = (String, Option<f64>);

/// Identifiers travel with observed scores. Always compare to an independently
/// retained plan. A producer can misreport measurements or interventions.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Receipt {
    pub plan_pin: String,
    pub arm: Arm,
    pub intervention_pin: String,
    pub rows: Vec<Row>,
    pub digest: String,
}

impl Receipt {
    pub fn capture(plan: &Plan, arm: Arm, rows: Vec<Row>) -> Result<Self> {
        let plan_pin = plan.pin()?;
        let intervention_pin = plan
            .interventions
            .get(&arm)
            .ok_or_else(|| Failure::Invalid("unplanned intervention".into()))?
            .clone();
        let digest = id(&(&plan_pin, arm, &intervention_pin, &rows));
        let result = Self {
            plan_pin,
            arm,
            intervention_pin,
            rows,
            digest,
        };
        result.verify(plan, arm)?;
        Ok(result)
    }
    fn verify(&self, p: &Plan, expected: Arm) -> Result<()> {
        require(
            self.plan_pin == p.pin()?
                && self.arm == expected
                && p.interventions.get(&expected) == Some(&self.intervention_pin),
            "stale plan or wrong intervention",
        )?;
        require(
            self.rows.iter().map(|r| &r.0).eq(p.cases.iter())
                && self.rows.iter().all(|r| r.1.is_none_or(f64::is_finite)),
            "ordered population or value mismatch",
        )?;
        require(
            self.digest == id(&(&self.plan_pin, self.arm, &self.intervention_pin, &self.rows)),
            "changed receipt",
        )
    }
}

#[derive(Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Contrast {
    Information,
    Allocation,
    EnabledMinusWithheld,
    Continuation,
    Acquisition,
    Computational,
    ShuffledControl,
    RivalControl,
}

impl Contrast {
    fn arms(self) -> (Arm, Arm) {
        use Arm::*;
        match self {
            Self::Information => (Base, Enabled),
            Self::Allocation => (Withheld, Base),
            Self::EnabledMinusWithheld => (Withheld, Enabled),
            Self::Continuation => (Once, Repeat),
            Self::Acquisition => (Denied, Offered),
            Self::Computational => (Reference, Alternative),
            Self::ShuffledControl => (Shuffled, Enabled),
            Self::RivalControl => (Rival, Enabled),
        }
    }
}

#[derive(Debug, Serialize)]
pub struct Comparison {
    pub contrast: Contrast,
    pub plan_pin: String,
    pub before: Arm,
    pub after: Arm,
    pub receipts: [String; 2],
    pub excluded: usize,
    pub coverage: Matched<f64>,
    /// None when there is no matched measurement. Larger scores are better.
    pub paired_totals: Option<[f64; 2]>,
    pub effect: Option<f64>,
    pub deltas: Vec<Row>,
}

/// Independent pairwise contrast. Differing scores may have different support.
/// Use decompose for an additive information and allocation comparison.
pub fn compare(p: &Plan, c: Contrast, before: &Receipt, after: &Receipt) -> Result<Comparison> {
    matched(p, c, before, after, None)
}
fn matched(
    p: &Plan,
    c: Contrast,
    before: &Receipt,
    after: &Receipt,
    common: Option<&[bool]>,
) -> Result<Comparison> {
    let (b, a) = c.arms();
    before.verify(p, b)?;
    after.verify(p, a)?;
    let mask = |r: &Receipt| {
        r.rows
            .iter()
            .enumerate()
            .filter(|(i, _)| common.is_none_or(|m| m[*i]))
            .map(|(_, v)| v.clone())
            .collect::<Vec<_>>()
    };
    let x = mask(before);
    let y = mask(after);
    let coverage = if x.is_empty() {
        Matched::default()
    } else {
        qualify_scores(&x, &y)?
    };
    let mut sums = [0f64; 2];
    let deltas = x
        .iter()
        .zip(&y)
        .map(|((k, l), (_, r))| {
            (
                k.clone(),
                l.zip(*r).map(|(u, v)| {
                    sums[0] += u;
                    sums[1] += v;
                    v - u
                }),
            )
        })
        .collect();
    require(sums.iter().all(|s| s.is_finite()), "paired totals overflow")?;
    let present = coverage.scored_pairs > 0;
    Ok(Comparison {
        contrast: c,
        plan_pin: p.pin()?,
        before: b,
        after: a,
        receipts: [before.digest.clone(), after.digest.clone()],
        excluded: p.cases.len() - x.len(),
        paired_totals: present.then_some(sums),
        effect: present.then_some(coverage.net),
        coverage,
        deltas,
    })
}

#[derive(Debug, Serialize)]
pub struct Decomposition {
    pub observed: BTreeMap<String, usize>,
    pub information: Comparison,
    pub allocation: Comparison,
    pub total: Comparison,
    /// Both endpoints on every available pair, including cases missing base.
    pub endpoint_pairs: Comparison,
    pub closure_residual: Option<f64>,
}
pub fn decompose(p: &Plan, e: &Receipt, b: &Receipt, w: &Receipt) -> Result<Decomposition> {
    e.verify(p, Arm::Enabled)?;
    b.verify(p, Arm::Base)?;
    w.verify(p, Arm::Withheld)?;
    let mut observed = BTreeMap::new();
    let common = (0..p.cases.len())
        .map(|i| {
            let mut code = String::new();
            for (k, r) in [('E', e), ('B', b), ('W', w)] {
                code.push(if r.rows[i].1.is_some() { k } else { '-' });
            }
            let full = code == "EBW";
            *observed.entry(code).or_insert(0) += 1;
            full
        })
        .collect::<Vec<_>>();
    let information = matched(p, Contrast::Information, b, e, Some(&common))?;
    let allocation = matched(p, Contrast::Allocation, w, b, Some(&common))?;
    let total = matched(p, Contrast::EnabledMinusWithheld, w, e, Some(&common))?;
    let endpoint_pairs = compare(p, Contrast::EnabledMinusWithheld, w, e)?;
    let closure_residual = match (total.effect, information.effect, allocation.effect) {
        (Some(t), Some(i), Some(a)) => {
            let v = t - (i + a);
            require(v.is_finite(), "closure overflow")?;
            Some(v)
        }
        _ => None,
    };
    Ok(Decomposition {
        observed,
        information,
        allocation,
        total,
        endpoint_pairs,
        closure_residual,
    })
}
