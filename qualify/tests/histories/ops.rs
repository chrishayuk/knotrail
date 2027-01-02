//! The operations that the engine is given, and how their values are saved.
use crate::model::{Kind, ALONE, DELAY, MAYBE, MODULUS, NEEDED};
use knotrail::{
    compute::{Call, Codec, Dependence, Input, Operations, Read, Wait},
    ordered2::{Occurrence, Outgoing, Value},
    pin, Pin,
};

const VERSION: u8 = 7;
const UNKNOWN: &str = "an occurrence with an unknown label";
const UNOBSERVED: &str = "ran without the observation it waits for";

/// Small arithmetic over what a graph declares.
pub struct Ops {
    /// Let every use depend on history, whatever it declares. The values stay
    /// the same, since an audit goes by the declaration.
    pub all_history: bool,
}
fn is_alone(edge: &Outgoing<'_>) -> bool {
    matches!(edge.record.get(ALONE), Some(Value::Bool(true)))
}
fn weight(edge: &Outgoing<'_>) -> u64 {
    edge.weight as u64
}
fn needed(node: &Occurrence<'_>) -> u64 {
    match node.record.get(NEEDED) {
        Some(Value::Uint(needed)) => needed,
        _ => 0,
    }
}
fn weighted(call: &Call<'_, u64>) -> u64 {
    let terms = call
        .inputs
        .iter()
        .filter_map(|i| Some(weight(&i.edge) * i.value()?));
    terms.sum()
}
/// What an audit takes from an input: how it came about, where the use
/// depends on that.
fn evidence(input: &Input<'_, u64>) -> u64 {
    let history = match is_alone(&input.edge) {
        true => None,
        false => input.history(),
    };
    match history {
        Some(pin) => pin[0].into(),
        None => input.value().copied().unwrap_or(0),
    }
}
impl Operations for Ops {
    type Value = u64;
    type Error = &'static str;
    fn version(&self) -> Pin {
        [VERSION; 32]
    }
    fn identity(&self, value: &u64) -> Pin {
        pin(&value.to_le_bytes())
    }
    fn delay(&self, edge: &Outgoing<'_>) -> u64 {
        match edge.record.get(DELAY) {
            Some(Value::Uint(delay)) => delay,
            _ => 0,
        }
    }
    fn dependence(&self, edge: &Outgoing<'_>, _: &Occurrence<'_>) -> Dependence {
        match is_alone(edge) && !self.all_history {
            true => Dependence::Value,
            false => Dependence::History,
        }
    }
    fn accepts_pending(&self, edge: &Outgoing<'_>) -> bool {
        edge.record.label == MAYBE
    }
    fn waits(&self, call: &Call<'_, u64>) -> Result<Vec<Wait>, &'static str> {
        Ok(match Kind::of(call.node.record.label) {
            Some(Kind::Needs) if call.observed.is_none() => vec![Wait::Observation],
            Some(Kind::Quorum) => {
                let arrived = call.inputs.iter().filter(|i| i.value().is_some()).count();
                let is_missing = |i: &&Input<'_, u64>| matches!(i.read(), Read::Pending);
                let missing = call.inputs.iter().filter(is_missing);
                match (arrived as u64) < needed(&call.node) {
                    true => missing.map(|i| Wait::Use(i.edge.id)).collect(),
                    false => vec![],
                }
            }
            _ => vec![],
        })
    }
    fn cost(&self, _: &Call<'_, u64>) -> u64 {
        1
    }
    fn run(&self, call: Call<'_, u64>) -> Result<u64, &'static str> {
        let observed = call.observed.copied().unwrap_or(0);
        let values = || call.inputs.iter().filter_map(|i| i.value().copied());
        let result = match Kind::of(call.node.record.label).ok_or(UNKNOWN)? {
            Kind::Sum => weighted(&call),
            Kind::Max => values().max().unwrap_or(0),
            Kind::First => {
                let counts = |i: &Input<'_, u64>| Some(weight(&i.edge) * i.value()? % MODULUS);
                let mut found = call.inputs.iter().filter_map(counts);
                found.find(|term| *term != 0).unwrap_or(0)
            }
            Kind::Needs => {
                call.observed.ok_or(UNOBSERVED)?;
                weighted(&call)
            }
            Kind::Quorum => values().count() as u64 + values().sum::<u64>(),
            Kind::Audit => call.inputs.iter().map(evidence).sum(),
        };
        Ok((result + observed) % MODULUS)
    }
}
/// Eight bytes for each value.
pub struct Bytes;
impl Codec for Bytes {
    type Value = u64;
    fn version(&self) -> knotrail::Pin {
        knotrail::pin(b"u64, little endian")
    }
    fn encode(&self, value: &u64) -> Vec<u8> {
        value.to_le_bytes().to_vec()
    }
    fn decode(&self, bytes: &[u8]) -> Option<u64> {
        Some(u64::from_le_bytes(bytes.try_into().ok()?))
    }
}
