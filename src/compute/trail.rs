//! Works out the provenance of one result when somebody asks, for sessions that
//! do not keep all of it.
use super::{
    step::{Context, Done, Fresh, Nothing, Step, Traces},
    timeline::Placed,
    Operations, Outcome, Place, Refusal,
};
use crate::Pin;
use std::collections::BTreeSet;

/// The provenance of the result at a place, from what it rests on. No operation
/// runs. None if that result, or one behind it, is not current.
///
/// Undelayed uses must not form a cycle.
pub(super) fn provenance<O: Operations>(
    context: &Context<'_, '_, O>,
    place: Place,
) -> Result<Option<Pin>, Refusal<O::Error>> {
    let mut known = Fresh::new();
    let is_known = find(context, &mut known, place)?;
    Ok(known.get(&place).filter(|_| is_known).map(|d| d.provenance))
}
/// Results with their provenance, and the places without any.
type Found<V> = (Vec<(Place, Placed<V>)>, BTreeSet<Place>);
/// The same for many places, each looked at once. What is found comes with its
/// result. The second part lists the places where nothing could be found.
pub(super) fn provenances<O: Operations>(
    context: &Context<'_, '_, O>,
    places: BTreeSet<Place>,
) -> Result<Found<O::Value>, Refusal<O::Error>> {
    let (mut known, mut missing) = (Fresh::new(), BTreeSet::new());
    for place in &places {
        if !find(context, &mut known, *place)? {
            missing.insert(*place);
        }
    }
    let known = known
        .into_iter()
        .filter(|(place, _)| places.contains(place));
    let placed = known.map(|(place, done)| {
        let (kept, provenance) = (done.kept, done.provenance);
        (place, Placed { kept, provenance })
    });
    Ok((placed.collect(), missing))
}
/// Add a place and all that it needs to what is known. Returns whether that was
/// possible.
fn find<O: Operations>(
    context: &Context<'_, '_, O>,
    known: &mut Fresh<O::Value>,
    place: Place,
) -> Result<bool, Refusal<O::Error>> {
    let nothing = Nothing::default();
    let looked = Context {
        traces: Traces::All,
        ..context.without_results(&nothing)
    };
    // What is on top is needed by something below it.
    let mut path = vec![place];
    while let Some(place) = path.last().copied() {
        if known.contains_key(&place) {
            path.pop();
            continue;
        }
        let held = context.results.at(place).zip(context.results.origin(place));
        let Some((kept, origin)) = held.filter(|_| !context.stale.contains(place)) else {
            return Ok(false);
        };
        let provenance = match context.traces.covers(place.1) {
            true => origin.provenance,
            false => match looked.look(known, place)? {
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
            saved_in: None,
            read: vec![],
        };
        known.insert(place, Box::new(done));
        path.pop();
    }
    Ok(true)
}
