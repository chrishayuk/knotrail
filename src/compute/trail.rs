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
    find(context, &mut known, place)?;
    Ok(known.get(&place).map(|done| done.provenance))
}
/// What is known of the provenance of many places.
pub(super) struct Found<V> {
    /// Results with their provenance.
    pub placed: Vec<(Place, Placed<V>)>,
    /// Nothing could be found, because it or something behind it is in doubt.
    pub missing: BTreeSet<Place>,
    /// The result is there, but something behind it was only let go of.
    pub behind_lost: BTreeSet<Place>,
}
/// The same for many places, each looked at once. What was itself only let go of is in no
/// part of the answer. Whoever restores it finds its provenance.
pub(super) fn provenances<O: Operations>(
    context: &Context<'_, '_, O>,
    places: BTreeSet<Place>,
) -> Result<Found<O::Value>, Refusal<O::Error>> {
    let mut known = Fresh::new();
    let (mut missing, mut behind_lost) = (BTreeSet::new(), BTreeSet::new());
    for place in &places {
        match find(context, &mut known, *place)? {
            None => {}
            Some(end) if !context.is_free(end) => _ = missing.insert(*place),
            Some(end) if end == *place => {}
            Some(_) => _ = behind_lost.insert(*place),
        }
    }
    let known = known
        .into_iter()
        .filter(|(place, _)| places.contains(place));
    let placed = known.map(|(place, done)| {
        let (kept, provenance) = (done.kept, done.provenance);
        (place, Placed { kept, provenance })
    });
    Ok(Found {
        placed: placed.collect(),
        missing,
        behind_lost,
    })
}
/// Add a place and all that it needs to what is known. Returns the first place found that
/// has no result that holds, which ends it.
fn find<O: Operations>(
    context: &Context<'_, '_, O>,
    known: &mut Fresh<O::Value>,
    place: Place,
) -> Result<Option<Place>, Refusal<O::Error>> {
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
            return Ok(Some(place));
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
            read: vec![],
        };
        known.insert(place, Box::new(done));
        path.pop();
    }
    Ok(None)
}
