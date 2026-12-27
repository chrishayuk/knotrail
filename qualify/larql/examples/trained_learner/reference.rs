//! The same learner with plain loops, and LARQL for the operations of the
//! model. It uses nothing of the engine and repeats every rule and constant of
//! the learner on purpose.
use super::plan::{Part, Plan, Weights};
use crate::model::Model;
use knotrail::Id;
use std::collections::BTreeMap;

/// One line of learning.
#[derive(Clone)]
pub struct Course {
    pub tokens: Vec<usize>,
    pub base: Weights,
    /// A tick and a layer whose feed-forward part gave nothing.
    pub silenced: Option<(usize, usize)>,
}
/// Everything about one tick.
pub struct Tick {
    /// What the graph had learned before it.
    pub weights: Weights,
    /// The result of every occurrence.
    pub values: BTreeMap<Id, Vec<f32>>,
    /// The scores without anything learned.
    pub frozen: Vec<f32>,
}
pub struct Run {
    pub ticks: Vec<Tick>,
    /// After the last tick.
    pub weights: Weights,
}
/// Keys and values of all ticks so far, for one layer.
type Kept = [Vec<Vec<f32>>; 2];

/// -ln of the probability that these scores gave a token.
pub fn loss(scores: &[f32], token: usize) -> f64 {
    probabilities(scores).1 - f64::from(scores[token]) + highest(scores)
}
fn highest(scores: &[f32]) -> f64 {
    let mut highest = scores[0];
    for score in scores {
        if *score > highest {
            highest = *score;
        }
    }
    f64::from(highest)
}
fn probabilities(scores: &[f32]) -> (Vec<f64>, f64) {
    let most = highest(scores);
    let mut out = Vec::with_capacity(scores.len());
    let mut total = 0.0;
    for score in scores {
        let e = (f64::from(*score) - most).exp();
        out.push(e);
        total += e;
    }
    for p in &mut out {
        *p /= total;
    }
    (out, total.ln())
}
/// What the learner concludes: its result and the weights that follow.
fn learn(
    model: &Model,
    plan: &Plan,
    last: &BTreeMap<Id, Vec<f32>>,
    now: &Weights,
    token: usize,
) -> (Vec<f32>, Weights) {
    let hidden = model.shape().hidden;
    let scores = &last[&plan.scores()];
    let x = &last[&plan.readout()][..hidden];
    let wrong = loss(scores, token) as f32;
    let mut e = probabilities(scores).0;
    e[token] -= 1.0;

    // Back through the table and the last norm.
    let n = hidden as f64;
    let mut u = vec![0.0f64; hidden];
    for (v, e) in e.iter().enumerate() {
        for (u, w) in u.iter_mut().zip(&model.table()[v * hidden..]) {
            *u += e * f64::from(*w);
        }
    }
    let (mut mean, mut variance) = (0.0, 0.0);
    for x in x {
        mean += f64::from(*x);
    }
    mean /= n;
    for x in x {
        variance += (f64::from(*x) - mean) * (f64::from(*x) - mean);
    }
    let d = (variance / n + model.shape().epsilon).sqrt();
    let (mut mean_u, mut mean_uz) = (0.0, 0.0);
    for j in 0..hidden {
        u[j] *= f64::from(model.last_gain()[j]);
        mean_u += u[j];
        mean_uz += u[j] * ((f64::from(x[j]) - mean) / d);
    }
    mean_u /= n;
    mean_uz /= n;
    let mut g = vec![];
    for id in plan.parts() {
        let mut sum = 0.0;
        for (j, c) in last[&id].iter().enumerate() {
            let z = (f64::from(x[j]) - mean) / d;
            sum += (u[j] - mean_u - z * mean_uz) / d * f64::from(*c);
        }
        g.push(sum);
    }
    let mut length = 0.0;
    for g in &g {
        length += g * g;
    }
    let step = 0.02 / f64::max(1.0, length.sqrt());

    let mut next = now.clone();
    for (weight, g) in next.scales.iter_mut().zip(g) {
        *weight = (f64::from(*weight) - step * g) as f32;
    }
    let before = last[&plan.learner()][1];
    let mut in_a_row = if wrong > 4.0 { before + 1.0 } else { 0.0 };
    let mut starts = 0.0;
    if let Some(weights) = &mut next.bonus {
        let recalled = last.get(&plan.bonus()).map_or(-1.0, |bonus| bonus[0]);
        if recalled >= 0.0 {
            for weight in weights {
                *weight = (f64::from(*weight) - e[recalled as usize]) as f32;
            }
        }
    } else if in_a_row == 3.0 {
        next.bonus = Some(vec![0.0]);
        (in_a_row, starts) = (0.0, 1.0);
    }
    let mut lesson = vec![wrong, in_a_row, starts];
    lesson.extend(&next.scales);
    lesson.extend(next.bonus.iter().flatten());
    (lesson, next)
}
fn plus(a: &[f32], b: &[f32]) -> Vec<f32> {
    a.iter().zip(b).map(|(a, b)| a + b).collect()
}
pub fn run(model: &Model, plan: &Plan, course: &Course) -> Result<Run, String> {
    let hidden = model.shape().hidden;
    let mut kept: Vec<Kept> = vec![Default::default(); plan.layers];
    let mut weights = course.base.clone();
    let mut ticks: Vec<Tick> = vec![];
    for (position, token) in course.tokens.iter().enumerate() {
        let mut values = BTreeMap::new();
        let (embedded, place) = (model.token(*token)?, model.place(position)?);
        let mut row = plus(&embedded, &place);
        values.insert(Plan::TOKEN, vec![*token as f32]);
        values.insert(Plan::CLOCK, vec![position as f32]);
        values.insert(Plan::EMBED, embedded);
        values.insert(Plan::PLACE, place);
        values.insert(Plan::START, row.clone());
        for (layer, [keys, seen]) in kept.iter_mut().enumerate() {
            let normed = model.norm(2 * layer, &row)?;
            let from = model.sees_from(layer, position);
            let [k, v] = [&*keys, &*seen]
                .map(|rows| rows[from..].iter().map(Vec::as_slice).collect::<Vec<_>>());
            let mixed = model.attention(layer, [from, position], normed.clone(), &k, &v)?;
            let (key, value) = (model.key(layer, &normed)?, model.value(layer, &normed)?);
            keys.push(key.clone());
            seen.push(value.clone());
            let sum = plus(&row, &mixed);
            let ready = model.norm(2 * layer + 1, &sum)?;
            let mut fed = model.feed(layer, &ready)?;
            if course.silenced == Some((position, layer)) {
                fed.fill(0.0);
            }
            row = plus(&sum, &fed);
            let all = [
                (Part::AttentionNorm, normed),
                (Part::Key, key),
                (Part::Value, value),
                (Part::Attention, mixed),
                (Part::AttentionSum, sum),
                (Part::FeedNorm, ready),
                (Part::Feed, fed),
                (Part::FeedSum, row.clone()),
            ];
            values.extend(all.map(|(part, value)| (plan.part(layer, part), value)));
        }
        let mut read = vec![0.0; hidden];
        for (n, (id, scale)) in plan.parts().iter().zip(&weights.scales).enumerate() {
            for (sum, c) in read.iter_mut().zip(&values[id]) {
                *sum = if n == 0 { scale * c } else { *sum + scale * c };
            }
        }
        let normed = model.norm(2 * plan.layers, &read)?;
        let mut scores = model.scores(&normed)?;
        let earlier = &course.tokens[..position];
        let recalled = earlier.iter().rposition(|other| other == token);
        let recalled = recalled.map_or(-1.0, |at| course.tokens[at + 1] as f32);
        if let Some(bonus) = &weights.bonus {
            if recalled >= 0.0 {
                for weight in bonus {
                    scores[recalled as usize] += weight;
                }
            }
            values.insert(plan.bonus(), [&[recalled][..], bonus].concat());
        }
        let so_far = course.tokens[..=position].iter().map(|token| *token as f32);
        values.insert(
            plan.recall(),
            [recalled].into_iter().chain(so_far).collect(),
        );
        values.insert(plan.readout(), [read, weights.scales.clone()].concat());
        values.insert(plan.last_norm(), normed);
        values.insert(plan.scores(), scores);
        let (lesson, next) = match ticks.last() {
            Some(last) => learn(model, plan, &last.values, &weights, *token),
            None => (vec![-1.0, 0.0, 0.0], weights.clone()),
        };
        values.insert(plan.learner(), lesson);
        let frozen = model.scores(&model.norm(2 * plan.layers, &row)?)?;
        ticks.push(Tick {
            weights,
            values,
            frozen,
        });
        weights = next;
    }
    Ok(Run { ticks, weights })
}
