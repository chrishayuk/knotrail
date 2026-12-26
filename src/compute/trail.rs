//! Works out the provenance of one result when somebody asks, for sessions that
//! do not keep all of it.
use super::{
    step::{Context, Done, Fresh, Nothing, Step, Traces},
    Operations, Outcome, Place, Refusal,
};
use crate::snapshot::Pin;

/// The provenance of the result at a place, from what it rests on. No operation
/// runs. None if that result, or one behind it, is not current.
///
/// Undelayed uses must not form a cycle.
pub(super) fn provenance<O: Operations>(
    context: &Context<'_, '_, O>,
    place: Place,
) -> Result<Option<Pin>, Refusal<O::Error>> {
    let nothing = Nothing::default();
    let looked = Context {
        traces: Traces::All,
        ..context.without_results(&nothing)
    };
    let mut known: Fresh<O::Value> = Fresh::new();
    // What is on top is needed by something below it.
    let mut path = vec![place];
    while let Some(place) = path.last().copied() {
        if known.contains_key(&place) {
            path.pop();
            continue;
        }
        let held = context.results.at(place).zip(context.results.origin(place));
        let Some((kept, origin)) = held.filter(|_| !context.stale.contains(place)) else {
            return Ok(None);
        };
        let provenance = match context.traces.covers(place.1) {
            true => origin.provenance,
            false => match looked.look(&known, place)? {
                Step::Needs(inputs) => {
                    path.extend(inputs);
                    continue;
                }
                Step::Ready(ready) => ready.provenance,
                Step::Done(done) => done.provenance,
            },
        };
        let done = Done {
            kept: kept.clone(),
            provenance,
            outcome: Outcome::SameCause,
            took: None,
            work: Default::default(),
        };
        known.insert(place, Box::new(done));
        path.pop();
    }
    Ok(known.get(&place).map(|done| done.provenance))
}
