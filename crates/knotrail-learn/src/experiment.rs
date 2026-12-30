use crate::{check, qualify, Failure, Matched, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
/// A single discovery intervention with a fixed evidence schedule.
pub struct Plan {
    /// Consumer and protocol identity.
    pub producer: String,
    /// Immutable starting revision or consumer checkpoint identity.
    pub start: String,
    /// Identity of the ordered assessment population.
    pub panel: String,
    /// Exact discovery source to withhold.
    pub target: String,
    /// Ordered continuation schedule.
    pub lessons: Vec<Lesson>,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
/// One planned or actually consumed block of evidence.
pub struct Lesson {
    /// Unique lesson identity within the schedule.
    pub id: String,
    /// Ordered random seeds, including a declared seed for deterministic runs.
    pub seed: Vec<u64>,
    /// Ordered evidence receipt containing positive "rows" and nonempty "digest".
    pub evidence: Value,
    /// Resource names and limits. An explicit zero is allowed.
    pub budget: BTreeMap<String, u64>,
    /// Offer identity to source identity. A target may occur at most once per lesson.
    pub scope: BTreeMap<String, String>,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
/// A consumer snapshot on the specified assessment panel.
pub struct Observation {
    /// Whether the target is eligible for discovery independently of execution.
    pub eligible: bool,
    /// Consumer revision identity.
    pub pin: String,
    /// Identity of the ordered assessment population.
    pub panel: String,
    /// Digest of the ordered outputs.
    pub output: String,
    /// Ordered case identifiers and optional integer scores. Higher is better.
    pub measures: Vec<(String, Option<i64>)>,
    /// Additional deterministic consumer observations.
    pub detail: Value,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
/// Receipt for a completed learning operation.
pub struct Step {
    #[serde(flatten)]
    /// Actual observed inputs and opportunity scope.
    pub used: Lesson,
    /// Decision record with a nonempty resulting "pin".
    pub result: Value,
}

impl Lesson {
    /// Discovery offers for this lesson. A listed source need not have been
    /// executed or have contributed to the resulting computation.
    pub fn offers(&self, source: &str) -> bool {
        self.scope.values().any(|id| id == source)
    }
}

/// Consumer boundary. Each reopen must allocate independent state. Reads and
/// mutations must return observations of actual use, including ordered evidence.
pub trait Subject {
    /// An isolated consumer session.
    type Run;
    /// Start independently from the immutable plan checkpoint.
    fn reopen(&self, plan: &Plan) -> Result<Self::Run>;
    /// Observe the same population without advancing learning.
    fn inspect(&self, run: &mut Self::Run) -> Result<Observation>;
    /// Disable the indicated discovery source and return its actual identity.
    fn withhold(&self, run: &mut Self::Run, target: &str) -> Result<String>;
    /// Continue learning and report actual consumed inputs, costs and decisions.
    fn advance(&self, run: &mut Self::Run, lesson: &Lesson) -> Result<Step>;
}

#[derive(Debug, PartialEq, Serialize)]
/// Lineage of one arm from original observation to final assessment.
pub struct Trace {
    /// Before any intervention.
    pub initial: Observation,
    /// Immediately before the first lesson.
    pub ready: Observation,
    /// Observed learning transitions in order.
    pub steps: Vec<Step>,
    /// Observation after all lessons.
    pub end: Observation,
}

impl Trace {
    /// Ordered acquisition history with the observed inputs and decisions.
    /// Each step's result includes its resulting revision under "pin".
    pub fn history(&self) -> impl Iterator<Item = (&Lesson, &Value)> {
        self.steps.iter().map(|s| (&s.used, &s.result))
    }
}

fn arm<S: Subject>(s: &S, p: &Plan, mask: bool) -> Result<Trace> {
    let mut run = s.reopen(p)?;
    let initial = s.inspect(&mut run)?;
    check(
        initial.pin == p.start
            && initial.panel == p.panel
            && initial.eligible
            && !initial.output.trim().is_empty(),
        "wrong starting observation",
    )?;
    if mask {
        check(
            s.withhold(&mut run, &p.target)? == p.target,
            "wrong intervention identity",
        )?;
    }
    let ready = s.inspect(&mut run)?;
    let mut expected = initial.clone();
    expected.eligible = !mask;
    check(
        ready == expected,
        "withholding must change discovery eligibility alone",
    )?;
    let mut steps = Vec::with_capacity(p.lessons.len());
    for lesson in &p.lessons {
        let step = s.advance(&mut run, lesson)?;
        let mut expected = lesson.clone();
        if mask {
            expected.scope.retain(|_, v| v != &p.target);
        }
        check(
            step.used == expected,
            &format!(
                "input, budget, seed or intervention drift in lesson {}",
                lesson.id
            ),
        )?;
        check(
            step.result["pin"]
                .as_str()
                .is_some_and(|x| !x.trim().is_empty()),
            "missing transition identity",
        )?;
        steps.push(step);
    }
    let end = s.inspect(&mut run)?;
    check(
        end.pin
            == steps
                .last()
                .ok_or_else(|| Failure::Invalid("missing step".into()))?
                .result["pin"]
            && end.panel == p.panel
            && !end.output.trim().is_empty()
            && end.eligible == ready.eligible,
        "unmatched final observation",
    )?;
    // Some consumers can only score after the first acquisition. When they
    // do report a baseline, its case identities must survive the continuation.
    if !initial.measures.is_empty() {
        check(
            initial
                .measures
                .iter()
                .map(|(id, _)| id)
                .eq(end.measures.iter().map(|(id, _)| id)),
            "case identities changed since baseline",
        )?;
    }
    Ok(Trace {
        initial,
        ready,
        steps,
        end,
    })
}

#[derive(Debug, PartialEq, Serialize)]
/// A completed, independently replayed pair of histories.
pub struct Comparison {
    /// Unchanged discovery eligibility.
    pub control: Trace,
    /// Discovery with the requested omission.
    pub withheld: Trace,
    /// Matched differences after all lessons.
    pub withheld_minus_control: Matched,
    /// Independent control replay matched every deterministic observation.
    pub control_replay_exact: bool,
    /// Independent withheld replay matched every deterministic observation.
    pub withheld_replay_exact: bool,
}

/// Execute control, withheld, restored control and repeated withheld runs.
/// The intervention may change only discovery eligibility before learning.
/// Returns an error on unobserved exposure, drift or a replay mismatch.
pub fn compare<S: Subject>(s: &S, p: &Plan) -> Result<Comparison> {
    check(
        !p.producer.trim().is_empty()
            && !p.start.trim().is_empty()
            && !p.panel.trim().is_empty()
            && !p.target.trim().is_empty()
            && !p.lessons.is_empty(),
        "incomplete plan",
    )?;
    let mut ids = BTreeSet::new();
    let mut exposed = false;
    for l in &p.lessons {
        check(
            !l.id.trim().is_empty()
                && ids.insert(&l.id)
                && !l.seed.is_empty()
                && !l.budget.is_empty()
                && l.budget.keys().all(|k| !k.trim().is_empty())
                && l.scope
                    .iter()
                    .all(|(k, v)| !k.trim().is_empty() && !v.trim().is_empty())
                && l.evidence["rows"].as_u64().unwrap_or(0) > 0
                && l.evidence["digest"]
                    .as_str()
                    .is_some_and(|d| !d.trim().is_empty()),
            "incomplete or repeated lesson",
        )?;
        let count = l.scope.values().filter(|v| **v == p.target).count();
        check(count <= 1, "ambiguous target occurrence")?;
        exposed |= count == 1;
    }
    if !exposed {
        return Err(Failure::Inconclusive("target never offered".into()));
    }
    let control = arm(s, p, false)?;
    let withheld = arm(s, p, true)?;
    check(control.initial == withheld.initial, "unequal starts")?;
    let matched = qualify(&control.end.measures, &withheld.end.measures)?;
    check(arm(s, p, false)? == control, "cold control replay diverged")?;
    check(
        arm(s, p, true)? == withheld,
        "cold intervention replay diverged",
    )?;
    Ok(Comparison {
        control,
        withheld,
        withheld_minus_control: matched,
        control_replay_exact: true,
        withheld_replay_exact: true,
    })
}
