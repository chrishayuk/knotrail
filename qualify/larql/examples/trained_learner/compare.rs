//! Whether a session is the reference, bit for bit.
use super::{
    keeper::{revision, Learned},
    plan::{Plan, Weights},
    reference::{Run, Tick},
    Outcome,
};
use crate::model::Model;
use knotrail::{
    ordered2::{Graph, Store},
    Id, Pin,
};

pub fn ensure(holds: bool, otherwise: &str) -> Outcome<()> {
    match holds {
        true => Ok(()),
        false => Err(otherwise.into()),
    }
}
pub fn bits(row: &[f32]) -> Vec<u32> {
    row.iter().map(|n| n.to_bits()).collect()
}
/// The content of the graph that has exactly these weights.
fn content(model: &Model, plan: &Plan, weights: &Weights) -> Outcome<Pin> {
    let first = plan.first(model, weights)?;
    let (pin, mut store) = (first.pin(), Store::new());
    first.admit(&mut store)?;
    let state = Graph::open(&store, pin)?.state();
    Ok(state)
}
/// Every occurrence of a tick, and nothing else, has the value of the
/// reference. Returns how many there are.
fn same_values(session: &Learned, graph: &Graph<'_>, tick: u64, expected: &Tick) -> Outcome<usize> {
    let ids: Vec<Id> = graph.nodes()?.iter().map(|node| node.id).collect();
    ensure(
        ids.iter().eq(expected.values.keys()),
        "other occurrences than the reference has",
    )?;
    for (id, value) in &expected.values {
        let found = session
            .value(tick, *id)
            .ok_or(format!("{id} has no value at {tick}"))?;
        if bits(found) != bits(value) {
            return Err(format!("{id} differs from the reference at tick {tick}").into());
        }
    }
    Ok(ids.len())
}
/// All values, weights and graphs from the given tick on.
pub fn same(session: &Learned, store: &Store<'_>, run: &Run, from: u64) -> Outcome<usize> {
    let (model, plan) = (&session.operations().model, &session.operations().plan);
    ensure(
        session.ticks() as usize <= run.ticks.len(),
        "more ticks than the reference has",
    )?;
    let mut compared = 0;
    for tick in from..session.ticks() {
        let expected = &run.ticks[tick as usize];
        let graph = Graph::open(store, revision(session, tick))?;
        let is_same = graph.state() == content(model, plan, &expected.weights)?;
        ensure(
            is_same,
            &format!("the graph differs from the reference at tick {tick}"),
        )?;
        compared += same_values(session, &graph, tick, expected)?;
    }
    let after = run
        .ticks
        .get(session.ticks() as usize)
        .map_or(&run.weights, |tick| &tick.weights);
    let last = Graph::open(store, session.revision())?;
    ensure(
        last.state() == content(model, plan, after)?,
        "the last graph differs from the reference",
    )?;
    Ok(compared)
}
