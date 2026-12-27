//! What the engine must have done, by the reference and by the operations' own
//! count. A comparison of values cannot tell whether an operation ran without
//! need, whether the engine counts its runs rightly, or whether a step of
//! learning goes downhill.
use super::{
    compare::ensure,
    courses::SILENCED_AT,
    keeper::{revision, Learned},
    plan::{role, Plan, Weights, AGO},
    reference::{self, Run, Tick},
};
use crate::model::Model;
use knotrail::ordered2::{Graph, Outgoing, Store, Value};
use knotrail_qualify::{
    expect::{key, Expected, Shown},
    Outcome,
};
use std::ops::Range;

fn bytes(row: &[f32]) -> Vec<u8> {
    row.iter().flat_map(|n| n.to_bits().to_le_bytes()).collect()
}
/// Give the places of some ticks their keys, from the graphs and the values of
/// the reference. Returns how many of the keys no place had before.
pub fn note(
    expected: &mut Expected,
    session: &Learned,
    store: &Store<'_>,
    run: &Run,
    ticks: Range<u64>,
) -> Outcome<u64> {
    let plan = session.operations().plan;
    let mut new = 0;
    for at in ticks {
        let tick = &run.ticks[at as usize];
        let graph = Graph::open(store, revision(session, at))?;
        // The bonus counts only where there is something to recall.
        let is_recalled = tick.values[&plan.recall()][0] >= 0.0;
        for (id, value) in &tick.values {
            let observed = (*id == Plan::TOKEN).then(|| bytes(value));
            let shown = |edge: &Outgoing<'_>| {
                let ago = match edge.record.get(AGO) {
                    Some(Value::Uint(ago)) => ago,
                    _ => 0,
                };
                if edge.record.label == role::COULD_ADD && !is_recalled {
                    return Shown::Blocked;
                }
                let then = at.checked_sub(ago).map(|then| &run.ticks[then as usize]);
                match then.and_then(|then| then.values.get(&edge.target)) {
                    Some(read) => Shown::Value(bytes(read)),
                    None => Shown::BeforeStart,
                }
            };
            let key = key(&graph, *id, observed.as_deref(), &[], shown)?;
            new += u64::from(expected.note(at, *id, key));
        }
    }
    Ok(new)
}
/// The operations ran as often as the engine says, and exactly where the
/// reference says that something they read is new.
pub fn ran(tick: u64, own: u64, reported: u64, new: u64) -> Outcome<()> {
    ensure(
        own == reported,
        &format!("{own} operations ran at tick {tick}, and the engine says {reported}"),
    )?;
    // The course with a silenced part saves what the layers below it gave, and
    // the main course finds that when it gets there.
    let is_found = own < new && tick >= SILENCED_AT as u64;
    ensure(
        own == new || is_found,
        &format!("{own} operations ran at tick {tick}, and {new} read something new"),
    )
}
/// No two places with one cause depend on different things.
pub fn causes(expected: &Expected, session: &Learned) -> Outcome<()> {
    match expected.coarser(session).first() {
        None => Ok(()),
        Some(wrong) => Err(wrong.clone().into()),
    }
}
/// The loss at a token, had the tick before it run with these weights.
fn loss_with(
    model: &Model,
    plan: &Plan,
    last: &Tick,
    weights: &Weights,
    token: usize,
) -> Outcome<f64> {
    let mut read = vec![0.0f32; model.shape().hidden];
    for (id, scale) in plan.parts().iter().zip(&weights.scales) {
        for (sum, part) in read.iter_mut().zip(&last.values[id]) {
            *sum += scale * part;
        }
    }
    let mut scores = model.scores(&model.norm(2 * plan.layers, &read)?)?;
    let recalled = last
        .values
        .get(&plan.bonus())
        .map_or(-1.0, |bonus| bonus[0]);
    if let Some(bonus) = weights.bonus.as_ref().filter(|_| recalled >= 0.0) {
        for weight in bonus {
            scores[recalled as usize] += weight;
        }
    }
    Ok(reference::loss(&scores, token))
}
/// Each step was taken to lower the loss at the token that had just come. So
/// with the weights after the step that loss must be lower than with those
/// before it. Returns at how many of the steps it is, of how many, and by how
/// much in all.
///
/// A learner that goes uphill agrees with a reference that does the same, bit
/// for bit. This does not.
pub fn downhill(
    model: &Model,
    plan: &Plan,
    run: &Run,
    tokens: &[usize],
) -> Outcome<(usize, usize, f64)> {
    let (mut lower, mut steps, mut gained) = (0, 0, 0.0);
    for (at, token) in tokens.iter().enumerate().take(run.ticks.len()).skip(1) {
        let before = &run.ticks[at].weights;
        let next = run.ticks.get(at + 1);
        let after = next.map_or(&run.weights, |next| &next.weights);
        if before == after {
            continue;
        }
        let last = &run.ticks[at - 1];
        let was = loss_with(model, plan, last, before, *token)?;
        let is = loss_with(model, plan, last, after, *token)?;
        steps += 1;
        lower += usize::from(is < was);
        gained += was - is;
    }
    ensure(
        2 * lower > steps && gained > 0.0,
        &format!("learning goes uphill: the loss is lower after {lower} of {steps} steps, by {gained:.4} in all"),
    )?;
    Ok((lower, steps, gained))
}
