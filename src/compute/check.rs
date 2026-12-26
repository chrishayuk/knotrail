//! Finds results that a run from nothing would not give.
use super::{
    memo::Memo,
    pass,
    stale::Stale,
    step::{Context, Fresh},
    timeline::{Held, Kept, Timeline},
    Dependence, Limits, Operations, Place, Refusal,
};
use crate::snapshot::{Error, Id};
use std::collections::BTreeSet;

/// An operation at which held results begin to differ from a run from nothing.
/// Nothing that it reads differs.
///
/// Either it takes more from an input than the value it declared to depend on,
/// or the identity of an input leaves something out, or the operation is not a
/// function of what the engine knows about.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mismatch {
    /// The tick of the result.
    pub tick: u64,
    /// The operation.
    pub node: Id,
    /// Its uses that [depend on a value alone](Dependence::Value), in row
    /// order. With none, the operation itself or its version is wrong.
    pub value_only: Vec<Id>,
}
/// Whether two results are the same as far as anybody can tell.
fn is_same<V>(held: &Kept<V>, cold: &Kept<V>) -> bool {
    held.cause == cold.cause
        && match (&held.held, &cold.held) {
            (Held::Value { identity: a, .. }, Held::Value { identity: b, .. }) => a == b,
            (Held::Pending(a), Held::Pending(b)) => a == b,
            _ => false,
        }
}
/// Compute everything that current results at some ticks rest on, reusing
/// nothing, and compare.
pub(super) fn run<O: Operations>(
    context: &Context<'_, '_, O>,
    limits: Limits,
    ticks: impl IntoIterator<Item = u64>,
) -> Result<Vec<Mismatch>, Refusal<O::Error>> {
    let mut wanted = BTreeSet::new();
    for tick in ticks {
        let held = context.results.during(tick);
        let places = held.map(|(id, _)| (tick, id));
        wanted.extend(places.filter(|place| !context.stale.contains(*place)));
    }
    let nothing = Context {
        ops: context.ops,
        graphs: context.graphs,
        evidence: context.evidence,
        results: &Timeline::default(),
        stale: &Stale::default(),
        memo: &Memo::new(0),
        archive: None,
        meter: context.meter,
    };
    let cold = pass::run(&nothing, limits, wanted)?;
    let mut found = vec![];
    for place in cold.keys() {
        if differs(context, &cold, *place) {
            found.extend(origin(context, &cold, *place)?);
        }
    }
    Ok(found)
}
fn differs<O: Operations>(
    context: &Context<'_, '_, O>,
    cold: &Fresh<O::Value>,
    place: Place,
) -> bool {
    let held = context.results.at(place);
    let held = held.filter(|_| !context.stale.contains(place));
    let pair = held.zip(cold.get(&place));
    pair.is_some_and(|(held, cold)| !is_same(held, &cold.kept))
}
/// The mismatch at a place that differs, unless something it reads differs too.
fn origin<O: Operations>(
    context: &Context<'_, '_, O>,
    cold: &Fresh<O::Value>,
    (tick, node): Place,
) -> Result<Option<Mismatch>, Error> {
    let graph = context.graphs.at(tick)?;
    let mut value_only = vec![];
    for edge in graph.row(node)?.uses() {
        let Some(at) = tick.checked_sub(context.ops.delay(edge)) else {
            continue;
        };
        if differs(context, cold, (at, edge.target)) {
            return Ok(None);
        }
        // It may not have existed yet.
        let Ok(target) = context.graphs.at(at)?.get(edge.target) else {
            continue;
        };
        if context.ops.dependence(edge, &target) == Dependence::Value {
            value_only.push(edge.id);
        }
    }
    Ok(Some(Mismatch {
        tick,
        node,
        value_only,
    }))
}
