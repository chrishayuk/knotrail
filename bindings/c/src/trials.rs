//! Requests about replacing part of a graph.
use crate::{
    boundary::Host,
    operations::Kept,
    refused::Refused,
    sessions::{self, ids, observations},
    wire::{count, edit, hex, list},
};
use knotrail::{
    substitution::{self, trial, Behaviour, Misfit, Panel, Point, Proposal, Scope, Verdict},
    Pin,
};
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::PoisonError,
};

type Result<T> = std::result::Result<T, Refused>;

/// Run the graph of a session and an edited one on the same observations, from an
/// empty history. The session stays as it is. Its operations, limits and stop
/// apply, and the edited graph is in the store afterwards, whatever the verdict.
pub(crate) fn compare(request: &Value, host: Option<Host>) -> Result<Value> {
    let region: BTreeSet<_> = ids(request, "region")?.into_iter().collect();
    let edits = list(request, "edits")?.iter().map(edit);
    let edits = edits.collect::<Result<Vec<_>>>()?;
    let cases = list(request, "cases")?.iter().map(observations);
    let cases = cases.collect::<Result<Vec<_>>>()?;
    let watched: BTreeSet<_> = ids(request, "watched")?.into_iter().collect();
    let needed = count(request, "needed")?;
    let kept = Kept::default();
    sessions::trying(request, |session, store| {
        let panel = Panel {
            operations: || session.operations().twin(host, &kept),
            options: session.options().clone(),
            observations: cases,
            scope: Scope::Graph,
            watched,
            needed,
            from: 0,
        };
        let proposal = Proposal {
            original: session.revision(),
            region: &region,
            edits: &edits,
        };
        let tried = trial(store, proposal, &panel)?;
        let (before, after) = (&tried.original.evidence, &tried.candidate.evidence);
        let (verdict, missing) = match tried.verdict() {
            Verdict::Accepted => ("accepted", None),
            Verdict::Rejected => ("rejected", None),
            Verdict::Insufficient(missing) => ("insufficient", Some(missing)),
            // A panel has neither terms nor a preference.
            Verdict::Within { .. } => ("within", None),
            Verdict::Preferred { .. } => ("preferred", None),
        };
        let difference = before.first_difference(after);
        Ok(json!({
            "verdict": verdict,
            "missing": missing,
            "difference": difference.map(|(tick, point)| json!([tick, named(&point)])),
            "seen": seen([before, after], &panel.watched, &kept),
            "unused": tried.unused,
            "commit": hex(&tried.receipt.candidate),
        }))
    })
}
fn named(point: &Point) -> Value {
    match point {
        Point::Use(id) => json!(["use", id]),
        Point::Occurrence(id) => json!(["occurrence", id]),
    }
}
/// For each tick and whatever is watched, its value in both versions.
fn seen(sides: [&Behaviour; 2], watched: &BTreeSet<u64>, kept: &Kept) -> Value {
    let kept = kept.lock().unwrap_or_else(PoisonError::into_inner);
    let value = |identity: Pin| kept.get(&identity).map(|value| hex(value));
    let nothing = BTreeMap::new();
    let ticks = 0..sides[0].0.len().max(sides[1].0.len());
    let tick = |at: usize| -> Value {
        let watched = watched.iter().map(|id| {
            let [before, after] = sides.map(|side| {
                let seen = side.0.get(at).unwrap_or(&nothing);
                seen.get(&Point::Occurrence(*id))
                    .and_then(|seen| seen.value)
                    .and_then(value)
            });
            json!([id, before, after])
        });
        watched.collect()
    };
    ticks.map(tick).collect()
}
impl<E: Into<Refused>> From<substitution::Refusal<E>> for Refused {
    fn from(refusal: substitution::Refusal<E>) -> Self {
        match refusal {
            substitution::Refusal::Misfit(misfit) => {
                let (what, id) = match misfit {
                    Misfit::Occurrence(id) => ("occurrence", Some(id)),
                    Misfit::Use(id) => ("use", Some(id)),
                    Misfit::Input(id) => ("input", Some(id)),
                    _ => ("unchanged", None),
                };
                Self::misfit(misfit, what, id)
            }
            substitution::Refusal::Contract(refusal) => refusal.into(),
            substitution::Refusal::Failed(failure) => failure.into(),
            substitution::Refusal::Displaced(displaced) => Self::request(displaced),
            _ => Self::request("the trial was refused"),
        }
    }
}
