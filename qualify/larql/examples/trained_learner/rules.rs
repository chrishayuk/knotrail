//! What each occurrence computes, and what the learner changes.
use super::{
    death, gradient,
    plan::{kind, role, Plan, AGO, AT},
};
use crate::model::{Answer, Model};
use knotrail::{
    compute::{Call, Codec, Dependence, Evolve, Operations},
    ordered2::{Edit, Occurrence, Outgoing, Value},
    pin, Id, Pin,
};
use knotrail_qualify::expect::Tally;
use std::sync::{
    atomic::{AtomicU64, Ordering::Relaxed},
    Arc,
};

/// A loss above this is large. After so many in a row the learner starts to use
/// what it recalls.
const LARGE: f32 = 4.0;
const PATIENCE: f32 = 3.0;
/// Nothing to recall, or nothing to learn from yet.
const NONE: f32 = -1.0;

/// What the learner found at a tick, as a row of numbers: the loss, how many
/// were large in a row, whether to start recalling, and all new weights. The
/// first tick has no weights, because nothing had been predicted.
pub mod lesson {
    pub const LOSS: usize = 0;
    pub const IN_A_ROW: usize = 1;
    pub const STARTS: usize = 2;
    pub const WEIGHTS: usize = 3;
}
#[derive(Clone)]
pub struct Rules {
    pub model: Arc<Model>,
    pub plan: Plan,
}
/// The inputs of a call by what they are for.
struct Inputs<'a, 'c>(&'a Call<'c, Vec<f32>>);
impl<'c> Inputs<'_, 'c> {
    /// What such uses read, without those that read a tick before the first.
    fn all(&self, role: &str) -> Vec<&'c [f32]> {
        let of_role = self.0.inputs.iter().filter(|i| i.edge.record.label == role);
        of_role
            .filter_map(|i| i.value().map(Vec::as_slice))
            .collect()
    }
    fn find(&self, role: &str) -> Option<&'c [f32]> {
        self.all(role).first().copied()
    }
    fn one(&self, role: &str) -> Result<&'c [f32], String> {
        self.find(role).ok_or(format!("no {role}"))
    }
    fn number(&self, role: &str) -> Result<f32, String> {
        self.one(role)?
            .first()
            .copied()
            .ok_or(format!("nothing in {role}"))
    }
}
/// A token as a number of 32 bits, which has every token exactly.
fn token(number: f32) -> Option<usize> {
    (number >= 0.0).then_some(number as usize)
}
impl Rules {
    fn answer(&self, call: &Call<'_, Vec<f32>>) -> Answer {
        let model = &self.model;
        let width = model.shape().hidden;
        let inputs = Inputs(call);
        let read = || inputs.one(role::READS);
        // The readout says its weights behind the row.
        let row = || read()?.get(..width).ok_or("a short row".to_string());
        let at = || match call.node.record.get(AT) {
            Some(Value::Uint(at)) => Ok(at as usize),
            _ => Err("no layer".to_string()),
        };
        match call.node.record.label {
            kind::TOKEN => call.observed.cloned().ok_or("no token came".into()),
            kind::EMBED => model.token(token(inputs.number(role::READS)?).ok_or("no token")?),
            kind::CLOCK => Ok(vec![inputs
                .find(role::BEFORE)
                .map_or(0.0, |before| before[0] + 1.0)]),
            kind::PLACE => model.place(inputs.number(role::READS)? as usize),
            kind::ADD => model.add(&inputs.all(role::READS)),
            kind::NORM => model.norm(at()?, row()?),
            kind::KEY => model.key(at()?, row()?),
            kind::VALUE => model.value(at()?, row()?),
            kind::ATTENTION => {
                let (keys, values) = (inputs.all(role::KEYS), inputs.all(role::VALUES));
                let position = inputs.number(role::POSITION)? as usize;
                let from = position.saturating_sub(keys.len());
                if from != model.sees_from(at()?, position) {
                    return Err("the text is longer than the graph looks back".into());
                }
                model.attention(at()?, [from, position], row()?.to_vec(), &keys, &values)
            }
            kind::FEED => model.feed(at()?, row()?),
            kind::READOUT => {
                let scales = call.inputs.iter().map(|input| input.edge.weight as f32);
                let scales: Vec<f32> = scales.collect();
                let parts = inputs.all(role::READS);
                let scaled = parts
                    .iter()
                    .zip(&scales)
                    .map(|(row, by)| model.scale(row, *by));
                let scaled: Vec<Vec<f32>> = scaled.collect();
                let rows: Vec<&[f32]> = scaled.iter().map(Vec::as_slice).collect();
                Ok([model.add(&rows)?, scales].concat())
            }
            kind::SCORES => {
                let mut scores = model.scores(row()?)?;
                if let Some([recalled, weights @ ..]) = inputs.find(role::COULD_ADD) {
                    let recalled = token(*recalled).and_then(|token| scores.get_mut(token));
                    let score = recalled.ok_or("nothing was recalled")?;
                    weights.iter().for_each(|weight| *score += weight);
                }
                Ok(scores)
            }
            kind::RECALL => {
                let now = inputs.number(role::READS)?;
                let before = inputs
                    .find(role::BEFORE)
                    .map_or(&[][..], |before| &before[1..]);
                let last = before.iter().rposition(|token| *token == now);
                let tokens = [before, &[now]].concat();
                let followed = last.map_or(NONE, |last| tokens[last + 1]);
                Ok([&[followed][..], &tokens].concat())
            }
            kind::BONUS => {
                let weights = call.inputs.iter().map(|input| input.edge.weight as f32);
                Ok([inputs.number(role::READS)?]
                    .into_iter()
                    .chain(weights)
                    .collect())
            }
            kind::LEARNER => self.learn(&inputs),
            other => Err(format!("nothing is known about {other}")),
        }
    }
    fn learn(&self, inputs: &Inputs<'_, '_>) -> Answer {
        let Some(scores) = inputs.find(role::LAST_SCORES) else {
            return Ok(vec![NONE, 0.0, 0.0]);
        };
        let width = self.model.shape().hidden;
        let came = token(inputs.number(role::READS)?).ok_or("no token")?;
        let (loss, slope) = gradient::error(scores, came)?;
        let at_row = gradient::behind(&self.model, &inputs.one(role::LAST_ROW)?[..width], &slope);
        let slopes = gradient::at_scales(&at_row, &inputs.all(role::LAST_PART));
        let scales = gradient::moved(&inputs.one(role::SCALES)?[width..], &slopes);
        let before = inputs.one(role::BEFORE)?[lesson::IN_A_ROW];
        let mut in_a_row = if loss as f32 > LARGE {
            before + 1.0
        } else {
            0.0
        };
        let mut starts = 0.0;
        let bonus = match inputs.find(role::WORTH) {
            Some(worth) => {
                let recalled = inputs
                    .find(role::LAST_WORTH)
                    .and_then(|last| token(last[0]));
                gradient::moved_bonus(&worth[1..], recalled.map_or(0.0, |token| slope[token]))
            }
            None if in_a_row == PATIENCE => {
                (in_a_row, starts) = (0.0, 1.0);
                vec![0.0]
            }
            None => vec![],
        };
        Ok([&[loss as f32, in_a_row, starts][..], &scales, &bonus].concat())
    }
}
fn bytes(row: &[f32]) -> Vec<u8> {
    row.iter().flat_map(|n| n.to_bits().to_le_bytes()).collect()
}
impl Operations for Rules {
    type Value = Vec<f32>;
    type Error = String;
    fn version(&self) -> Pin {
        pin(&[&self.model.version()[..], b"trained learner 1"].concat())
    }
    fn identity(&self, row: &Vec<f32>) -> Pin {
        pin(&bytes(row))
    }
    fn delay(&self, edge: &Outgoing<'_>) -> u64 {
        match edge.record.get(AGO) {
            Some(Value::Uint(ticks)) => ticks,
            _ => 0,
        }
    }
    /// Safe, because the identity covers every bit of a row and nothing asks how
    /// it came about.
    fn dependence(&self, _: &Outgoing<'_>, _: &Occurrence<'_>) -> Dependence {
        Dependence::Value
    }
    fn is_candidate(&self, edge: &Outgoing<'_>) -> bool {
        edge.record.label == role::COULD_ADD
    }
    /// The bonus counts only if there is something to recall.
    fn select(&self, call: &Call<'_, Vec<f32>>) -> Result<Vec<Id>, String> {
        let candidates = call.inputs.iter().filter(|i| self.is_candidate(&i.edge));
        match Inputs(call)
            .find(role::RECALLS)
            .and_then(|recall| token(recall[0]))
        {
            Some(_) => Ok(candidates.map(|i| i.edge.id).collect()),
            None => Ok(vec![]),
        }
    }
    fn size(&self, row: &Vec<f32>) -> usize {
        size_of::<Vec<f32>>() + 4 * row.capacity()
    }
    fn run(&self, call: Call<'_, Vec<f32>>) -> Answer {
        RAN.count();
        self.answer(&call)
    }
}
impl Evolve for Rules {
    fn is_editor(&self, node: &Occurrence<'_>) -> bool {
        node.record.label == kind::LEARNER
    }
    fn edits(&self, _: &Occurrence<'_>, found: &Vec<f32>) -> Vec<Edit> {
        let weights = &found[lesson::WEIGHTS..];
        if weights.is_empty() {
            return vec![];
        }
        let (scales, bonus) = weights.split_at(self.plan.parts().len());
        let edits = || {
            let mut edits = vec![Edit::SetRow(self.plan.readout(), self.plan.scaled(scales)?)];
            if found[lesson::STARTS] == 1.0 {
                edits.extend(self.plan.start_recalling(bonus)?);
            } else if !bonus.is_empty() {
                edits.push(Edit::SetRow(self.plan.bonus(), self.plan.worth(bonus)?));
            }
            Ok::<_, knotrail::Error>(edits)
        };
        // Labels are constants, so there is nothing that could fail here. A
        // weight that is not finite is refused with the commit.
        edits().unwrap_or_default()
    }
}
/// Runs in this process, counted here and not by the engine.
static RAN: Tally = Tally::new();
pub fn ran() -> u64 {
    RAN.so_far()
}
/// How rows are saved.
pub struct Rows;
/// Rows that were encoded, which only a save does.
static ENCODED: AtomicU64 = AtomicU64::new(0);
pub fn encoded() -> u64 {
    ENCODED.load(Relaxed)
}
impl Codec for Rows {
    type Value = Vec<f32>;
    fn version(&self) -> knotrail::Pin {
        knotrail::pin(b"binary32, little endian")
    }
    fn encode(&self, row: &Vec<f32>) -> Vec<u8> {
        ENCODED.fetch_add(1, Relaxed);
        death::encoding();
        bytes(row)
    }
    fn decode(&self, bytes: &[u8]) -> Option<Vec<f32>> {
        let (numbers, rest) = bytes.as_chunks::<4>();
        let numbers = numbers.iter().map(|b| f32::from_le_bytes(*b)).collect();
        rest.is_empty().then_some(numbers)
    }
}
