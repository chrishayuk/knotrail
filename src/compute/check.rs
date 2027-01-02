//! Finds results that a run from nothing would not give.
use super::{
    options::Limits,
    pass,
    step::{Context, Fresh, Nothing, Step},
    timeline::{Held, Kept},
    Dependence, Operations, Place, Read, Refusal,
};
use crate::{ordered2::Maps, Id};
use std::collections::BTreeSet;

/// An operation at which held results begin to differ from a run from nothing.
/// None of the inputs that it read is known to differ.
///
/// The cause can be a use that needs more than the value it declared to depend
/// on, an operation that is not a function of what the engine knows about, a
/// version that did not change with the operation, or an
/// [identity](Operations::identity) that leaves something out. A value whose
/// identity leaves something out counts as equal here too. The fault can then
/// lie further back than the operation that is named. It can also have been
/// put right since, by [releasing](super::Session::release) its result.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Mismatch {
    /// The tick of the result.
    pub tick: u64,
    /// The operation.
    pub node: Id,
    /// The uses it read that [depend on a value alone](Dependence::Value), in
    /// row order.
    pub value_only: Vec<Id>,
    /// The uses whose input had no current result to compare, in row order.
    /// The difference may have begun there instead.
    pub unchecked: Vec<Id>,
}
/// What [`Session::check`](super::Session::check) says about the results at some
/// ticks.
///
/// An empty list of mismatches says nothing about a result that could not be
/// compared. [`Checked::is_clean`] is only true if there is none of these either.
#[derive(Clone, Debug, PartialEq, Eq)]
#[must_use = "results that were not compared may be wrong"]
#[non_exhaustive]
pub struct Checked {
    /// Where differences begin.
    pub mismatches: Vec<Mismatch>,
    /// Number of results at these ticks that were compared.
    pub compared: usize,
    /// Number of results at these ticks that this session does not have now: they
    /// are [lost](super::Status::Lost), were released or are in doubt. Nothing is
    /// said about them. Settle or demand them first.
    pub not_compared: usize,
}
impl Checked {
    /// Whether every result at these ticks was compared and none differs.
    pub fn is_clean(&self) -> bool {
        self.mismatches.is_empty() && self.not_compared == 0
    }
}
/// How a held result compares with one established from nothing.
#[derive(PartialEq, Eq)]
enum Verdict {
    Same,
    Differs,
    /// No current result is held.
    Unknown,
}
fn is_same<O: Operations>(ops: &O, held: &Kept<O::Value>, cold: &Kept<O::Value>) -> bool {
    held.cause == cold.cause
        && match (&held.held, &cold.held) {
            (Held::Value { .. }, Held::Value { .. }) => held.identity(ops) == cold.identity(ops),
            (Held::Pending(a), Held::Pending(b)) => a == b,
            _ => false,
        }
}
struct Comparison<'a, 'p, 'g, O: Operations> {
    held: &'a Context<'p, 'g, O>,
    /// The same evidence and graphs, but no results.
    nothing: &'a Context<'a, 'g, O>,
    cold: &'a Fresh<O::Value>,
}
/// Compute everything that current results at some ticks rest on, reusing and
/// sharing nothing, and compare.
pub(super) fn run<O: Operations>(
    context: &Context<'_, '_, O>,
    limits: Limits,
    ticks: impl IntoIterator<Item = u64>,
    // Those that are in doubt at every tick.
    whole: &[Id],
) -> Result<Checked, Refusal<O::Error>> {
    let ticks: BTreeSet<u64> = ticks.into_iter().collect();
    let end = ticks.last().map_or(0, |last| last + 1);
    let stale = context.stale.places(end, whole);
    let not_compared = stale.filter(|(tick, _)| ticks.contains(tick)).count();
    let mut wanted = BTreeSet::new();
    for tick in ticks {
        let held = context.results.during(tick);
        let places = held.map(|(id, _)| (tick, id));
        wanted.extend(places.filter(|place| !context.stale.contains(*place)));
    }
    let compared = wanted.len();
    let nothing = Nothing::default();
    let nothing = context.without_results(&nothing);
    let cold = pass::run(&nothing, limits, wanted)?.kept;
    let comparison = Comparison {
        held: context,
        nothing: &nothing,
        cold: &cold,
    };
    let mut found = vec![];
    for place in cold.keys() {
        if comparison.verdict(*place) == Verdict::Differs {
            found.extend(comparison.origin(*place)?);
        }
    }
    Ok(Checked {
        mismatches: found,
        compared,
        not_compared,
    })
}
impl<O: Operations> Comparison<'_, '_, '_, O> {
    fn verdict(&self, place: Place) -> Verdict {
        let results = self.held.results;
        let held = results.at(place).zip(results.origin(place));
        let held = held.filter(|_| !self.held.stale.contains(place));
        let Some(((kept, origin), cold)) = held.zip(self.cold.get(&place)) else {
            return Verdict::Unknown;
        };
        let is_traced = self.held.traces.covers(place.1);
        let has_same_history = !is_traced || origin.provenance == cold.provenance;
        match is_same(self.held.ops, kept, &cold.kept) && has_same_history {
            true => Verdict::Same,
            false => Verdict::Differs,
        }
    }
    /// The mismatch at a place that differs, unless something it read differs
    /// too. What a run read has no loops, so one is found for any difference.
    fn origin(&self, place: Place) -> Result<Option<Mismatch>, Refusal<O::Error>> {
        let (tick, node) = place;
        let (mut value_only, mut unchecked) = (vec![], vec![]);
        // A replaced result reads nothing.
        if let Step::Ready(ready) = self.nothing.look(self.cold, place)? {
            for input in &ready.inputs {
                let edge = &input.edge;
                let is_read = matches!(input.given(), Read::Value(_) | Read::Pending);
                let at = tick.checked_sub(self.held.ops.delay(edge));
                let Some(at) = at.filter(|_| is_read) else {
                    continue;
                };
                match self.verdict((at, edge.target)) {
                    Verdict::Same => {}
                    Verdict::Differs => return Ok(None),
                    Verdict::Unknown => unchecked.push(edge.id),
                }
                let target = self.held.graphs.at(at)?.node(edge.target)?;
                if self.held.ops.dependence(edge, &target) == Dependence::Value {
                    value_only.push(edge.id);
                }
            }
        }
        Ok(Some(Mismatch {
            tick,
            node,
            value_only,
            unchecked,
        }))
    }
}
