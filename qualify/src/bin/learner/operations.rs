//! What the occurrences compute, and what the learner changes.
use super::death;
use knotrail::{
    compute::{Call, Codec, Evolve, Input, Operations},
    ordered2::{Body, EdgeDecl, Edit, Occurrence, Outgoing},
    pin, Error, Id, Pin,
};

pub const TRUTH: Id = 1;
pub const MODEL: Id = 2;
pub const LEARNER: Id = 3;
/// The term that reads a sensor has the ID of the sensor plus this.
pub const TERMS: Id = 1 << 40;
/// Likewise the use of a term by the model, and what the learner has for each
/// sensor.
const ADDS_UP: Id = 2 << 40;
const WATCHES: Id = 3 << 40;

/// How large an error is too large, for how many ticks in a row, and how far
/// one error moves a weight.
const LARGE: f64 = 0.5;
const PATIENCE: u64 = 3;
const RATE: f64 = 0.25;

pub mod kind {
    pub const SENSOR: &str = "Sensor";
    pub const STATION: &str = "Station";
    pub const TRUTH: &str = "Truth";
    pub const TERM: &str = "Term";
    pub const MODEL: &str = "Model";
    pub const LEARNER: &str = "Learner";
}
pub mod role {
    /// A term reads its sensor. The weight of this use is what is learned.
    pub const WEIGHS: &str = "WEIGHS";
    pub const ADDS: &str = "ADDS";
    pub const COMPARES: &str = "COMPARES";
    /// The learner reads itself, one tick ago.
    pub const BEFORE: &str = "BEFORE";
    /// The learner reads a term, or could still make one of this sensor.
    pub const LEARNS: &str = "LEARNS";
    pub const COULD_ADD: &str = "COULD_ADD";
}

#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Number(f64),
    Term {
        weight: f64,
        read: f64,
        product: f64,
    },
    Lesson(Lesson),
}
/// What the learner concluded at a tick.
#[derive(Clone, Debug, PartialEq)]
pub struct Lesson {
    pub error: f64,
    pub large_in_a_row: u64,
    /// The new weight for each sensor in use.
    pub weights: Vec<(Id, f64)>,
    pub added: Option<Id>,
}
fn number(input: Option<&Input<'_, Value>>) -> Result<f64, String> {
    match input.and_then(Input::value) {
        Some(Value::Number(number)) => Ok(*number),
        other => Err(format!("{other:?} is no number")),
    }
}

pub struct Rules;
impl Rules {
    fn learn(call: &Call<'_, Value>) -> Result<Lesson, String> {
        let find = |role| call.inputs.iter().find(|i| i.edge.record.label == role);
        let mut compared = call.inputs.iter();
        let mut compared = || compared.find(|i| i.edge.record.label == role::COMPARES);
        let (truth, prediction) = (number(compared())?, number(compared())?);
        let error = truth - prediction;
        let before = match find(role::BEFORE).and_then(Input::value) {
            Some(Value::Lesson(lesson)) => lesson.large_in_a_row,
            _ => 0,
        };
        let mut weights = vec![];
        for input in call.inputs {
            if let Some(Value::Term { weight, read, .. }) = input.value() {
                let weight = weight + RATE * error * read;
                weights.push((input.edge.target - TERMS, weight));
            }
        }
        let is_large = error.abs() > LARGE;
        let large_in_a_row = if is_large { before + 1 } else { 0 };
        let is_enough = large_in_a_row == PATIENCE;
        let next = find(role::COULD_ADD).map(|input| input.edge.target);
        Ok(Lesson {
            error,
            large_in_a_row: if is_enough { 0 } else { large_in_a_row },
            weights,
            added: next.filter(|_| is_enough),
        })
    }
}
impl Operations for Rules {
    type Value = Value;
    type Error = String;
    fn version(&self) -> Pin {
        pin(b"knotrail.qualify.learner.1")
    }
    fn identity(&self, value: &Value) -> Pin {
        pin(&Bytes.encode(value))
    }
    fn delay(&self, edge: &Outgoing<'_>) -> u64 {
        (edge.record.label == role::BEFORE).into()
    }
    fn size(&self, value: &Value) -> usize {
        Bytes.encode(value).len()
    }
    fn run(&self, call: Call<'_, Value>) -> Result<Value, String> {
        match call.node.record.label {
            kind::SENSOR => Ok(call.observed.cloned().unwrap_or(Value::Number(0.0))),
            kind::TRUTH => call.observed.cloned().ok_or("nothing is known".into()),
            kind::STATION => {
                let mut sum = 0.0;
                for input in call.inputs {
                    sum += number(Some(input))?;
                }
                Ok(Value::Number(sum))
            }
            kind::TERM => {
                let [input] = call.inputs else {
                    return Err("a term reads one sensor".into());
                };
                let (weight, read) = (input.edge.weight, number(Some(input))?);
                let product = weight * read;
                Ok(Value::Term {
                    weight,
                    read,
                    product,
                })
            }
            kind::MODEL => {
                let mut sum = 0.0;
                for input in call.inputs {
                    match input.value() {
                        Some(Value::Term { product, .. }) => sum += product,
                        other => return Err(format!("{other:?} is no term")),
                    }
                }
                Ok(Value::Number(sum))
            }
            kind::LEARNER => Ok(Value::Lesson(Self::learn(&call)?)),
            label => Err(format!("unknown operation {label}")),
        }
    }
}
impl Evolve for Rules {
    fn is_editor(&self, node: &Occurrence<'_>) -> bool {
        node.record.label == kind::LEARNER
    }
    fn edits(&self, _: &Occurrence<'_>, value: &Value) -> Vec<Edit> {
        let Value::Lesson(lesson) = value else {
            return vec![];
        };
        // Labels are constants, so only a weight that is not finite fails, and
        // the commit then refuses the tick.
        let weights = lesson.weights.iter();
        let mut edits: Vec<Edit> = weights
            .filter_map(|(sensor, weight)| Some(Edit::ReplaceEdge(weighs(*sensor, *weight).ok()?)))
            .collect();
        if let Some(sensor) = lesson.added {
            edits.extend(added(sensor, lesson.weights.len()).unwrap_or_default());
        }
        edits
    }
}
fn link(id: Id, target: Id, weight: f64, role: &str) -> Result<EdgeDecl, Error> {
    Ok(EdgeDecl {
        id,
        target,
        port: 0,
        weight,
        body: Body::new(role, 1, &[])?,
    })
}
/// The use of a sensor by its station or by one of the three.
pub fn plain(id: Id, target: Id, role: &str) -> Result<EdgeDecl, Error> {
    link(id, target, 1.0, role)
}
pub fn weighs(sensor: Id, weight: f64) -> Result<EdgeDecl, Error> {
    link(TERMS + sensor, sensor, weight, role::WEIGHS)
}
pub fn adds(sensor: Id) -> Result<EdgeDecl, Error> {
    plain(ADDS_UP + sensor, TERMS + sensor, role::ADDS)
}
pub fn learns(sensor: Id) -> Result<EdgeDecl, Error> {
    plain(WATCHES + sensor, TERMS + sensor, role::LEARNS)
}
pub fn could_add(sensor: Id) -> Result<EdgeDecl, Error> {
    plain(WATCHES + sensor, sensor, role::COULD_ADD)
}
/// A new term, read last by the model.
fn added(sensor: Id, terms: usize) -> Result<Vec<Edit>, Error> {
    Ok(vec![
        Edit::PutNode(TERMS + sensor, Body::new(kind::TERM, 1, &[])?),
        Edit::SetRow(TERMS + sensor, vec![weighs(sensor, 0.0)?]),
        Edit::InsertEdge(MODEL, terms, adds(sensor)?),
        Edit::ReplaceEdge(learns(sensor)?),
    ])
}

/// How results and observations are saved.
pub struct Bytes;
mod tag {
    pub const NUMBER: u64 = 0;
    pub const TERM: u64 = 1;
    pub const LESSON: u64 = 2;
}
impl Codec for Bytes {
    type Value = Value;
    fn version(&self) -> Pin {
        pin(b"tagged words, little endian")
    }
    fn encode(&self, value: &Value) -> Vec<u8> {
        death::encoding();
        let words = match value {
            Value::Number(number) => vec![tag::NUMBER, number.to_bits()],
            Value::Term {
                weight,
                read,
                product,
            } => {
                let [weight, read, product] = [weight, read, product].map(|n| n.to_bits());
                vec![tag::TERM, weight, read, product]
            }
            Value::Lesson(lesson) => {
                // No sensor has ID zero.
                let added = lesson.added.unwrap_or(0);
                let mut words = vec![tag::LESSON, lesson.error.to_bits()];
                words.extend([lesson.large_in_a_row, added]);
                let weights = lesson.weights.iter();
                words.extend(weights.flat_map(|(sensor, weight)| [*sensor, weight.to_bits()]));
                words
            }
        };
        words.into_iter().flat_map(u64::to_le_bytes).collect()
    }
    fn decode(&self, bytes: &[u8]) -> Option<Value> {
        let words = bytes.chunks(8).map(|word| word.try_into().ok());
        let words = words.map(|word| Some(u64::from_le_bytes(word?)));
        match words.collect::<Option<Vec<u64>>>()?[..] {
            [tag::NUMBER, number] => Some(Value::Number(f64::from_bits(number))),
            [tag::TERM, weight, read, product] => Some(Value::Term {
                weight: f64::from_bits(weight),
                read: f64::from_bits(read),
                product: f64::from_bits(product),
            }),
            [tag::LESSON, error, large_in_a_row, added, ref weights @ ..]
                if weights.len() % 2 == 0 =>
            {
                let weights = weights.chunks(2).map(|w| (w[0], f64::from_bits(w[1])));
                Some(Value::Lesson(Lesson {
                    error: f64::from_bits(error),
                    large_in_a_row,
                    weights: weights.collect(),
                    added: Some(added).filter(|added| *added != 0),
                }))
            }
            _ => None,
        }
    }
}
