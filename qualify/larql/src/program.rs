//! The model as a graph: one occurrence for each operation at each position.
use crate::model::{Answer, Model};
use knotrail::{
    compute::{Call, Codec, Dependence, Operations, Options},
    ordered2::{Body, EdgeDecl, Edit, Occurrence, Outgoing, Value},
    pin, Error, Id, Pin,
};
use std::sync::Arc;

pub const TOKEN: &str = "Token";
pub const PLACE: &str = "Place";
pub const ADD: &str = "Add";
pub const SUBTRACT: &str = "Subtract";
pub const NORM: &str = "Norm";
const KEY: &str = "Key";
const VALUE: &str = "Value";
const ATTENTION: &str = "Attention";
const FEED: &str = "Feed";
const SCORES: &str = "Scores";
/// Writes down how its input came about.
pub const AUDIT: &str = "Audit";
/// Which token, position, norm or layer an operation is about.
const AT: &str = "at";
const POSITION: &str = "position";
const FROM: &str = "from";
const READS: &str = "READS";
const READS_KEY: &str = "READS_KEY";
const READS_VALUE: &str = "READS_VALUE";
const READS_HISTORY: &str = "READS_HISTORY";

/// Operations of one layer at one position, by their offset.
const PER_LAYER: usize = 8;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    AttentionNorm,
    Key,
    Value,
    Attention,
    AttentionSum,
    FeedNorm,
    Feed,
    FeedSum,
}
/// Where everything is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Plan {
    pub layers: usize,
    pub positions: usize,
}
impl Plan {
    fn at(&self, position: usize, offset: usize) -> Id {
        let stride = 4 + PER_LAYER * self.layers;
        (1 + position * stride + offset) as Id
    }
    pub fn token(&self, position: usize) -> Id {
        self.at(position, 0)
    }
    pub fn place(&self, position: usize) -> Id {
        self.at(position, 1)
    }
    /// The sum of the two.
    pub fn start(&self, position: usize) -> Id {
        self.at(position, 2)
    }
    pub fn part(&self, layer: usize, position: usize, part: Part) -> Id {
        self.at(position, 3 + PER_LAYER * layer + part as usize)
    }
    pub fn last_norm(&self, position: usize) -> Id {
        self.at(position, 3 + PER_LAYER * self.layers)
    }
    pub fn scores(&self) -> Id {
        self.at(self.positions, 0)
    }
    pub fn audit(&self) -> Id {
        self.scores() + 1
    }
    /// What a layer reads.
    pub fn input_of(&self, layer: usize, position: usize) -> Id {
        match layer.checked_sub(1) {
            Some(before) => self.part(before, position, Part::FeedSum),
            None => self.start(position),
        }
    }
    fn edge(&self, owner: Id, slot: usize) -> Id {
        owner * (2 * self.positions as Id + 4) + slot as Id
    }
    pub fn reads(&self, owner: Id, targets: &[Id]) -> Result<Edit, Error> {
        self.row(owner, &[(READS, targets)])
    }
    /// An operation that keeps a record of how another came about.
    pub fn audit_of(&self, target: Id) -> Result<Vec<Edit>, Error> {
        let audit = self.audit();
        let reads = self.row(audit, &[(READS_HISTORY, &[target])])?;
        Ok(vec![put(audit, AUDIT, 0)?, reads])
    }
    fn row(&self, owner: Id, uses: &[(&str, &[Id])]) -> Result<Edit, Error> {
        let uses = uses
            .iter()
            .flat_map(|(role, t)| t.iter().map(move |t| (role, *t)));
        let uses = uses.enumerate().map(|(slot, (role, target))| {
            Ok(EdgeDecl {
                id: self.edge(owner, slot),
                target,
                port: 0,
                weight: 1.0,
                body: Body::new(role, 1, &[])?,
            })
        });
        Ok(Edit::SetRow(owner, uses.collect::<Result<_, Error>>()?))
    }
    /// The complete graph for some tokens.
    pub fn declare(&self, model: &Model, tokens: &[usize]) -> Result<Vec<Edit>, Error> {
        let mut edits = vec![];
        for (position, token) in tokens.iter().enumerate() {
            let of = |layer, part| self.part(layer, position, part);
            let start = self.start(position);
            edits.push(put(self.token(position), TOKEN, *token)?);
            edits.push(put(self.place(position), PLACE, position)?);
            edits.push(put(start, ADD, 0)?);
            edits.push(self.reads(start, &[self.token(position), self.place(position)])?);
            for layer in 0..self.layers {
                let into = self.input_of(layer, position);
                let [norm, key, value] =
                    [Part::AttentionNorm, Part::Key, Part::Value].map(|p| of(layer, p));
                edits.push(put(norm, NORM, 2 * layer)?);
                edits.push(self.reads(norm, &[into])?);
                edits.push(put(key, KEY, layer)?);
                edits.push(self.reads(key, &[norm])?);
                edits.push(put(value, VALUE, layer)?);
                edits.push(self.reads(value, &[norm])?);

                let from = model.sees_from(layer, position);
                let sources = |part| -> Vec<Id> {
                    let sources = from..position;
                    sources.map(|p| self.part(layer, p, part)).collect()
                };
                let attention = of(layer, Part::Attention);
                let properties = [AT, FROM, POSITION].into_iter();
                let properties = properties.zip([layer, from, position]);
                let properties: Vec<_> = properties
                    .map(|(name, n)| (name, Value::Uint(n as u64)))
                    .collect();
                edits.push(Edit::PutNode(
                    attention,
                    Body::new(ATTENTION, 1, &properties)?,
                ));
                let (keys, values) = (sources(Part::Key), sources(Part::Value));
                let uses = [
                    (READS, &[norm][..]),
                    (READS_KEY, &keys),
                    (READS_VALUE, &values),
                ];
                edits.push(self.row(attention, &uses)?);

                let sum = of(layer, Part::AttentionSum);
                edits.push(put(sum, ADD, 0)?);
                edits.push(self.reads(sum, &[into, attention])?);
                let norm = of(layer, Part::FeedNorm);
                edits.push(put(norm, NORM, 2 * layer + 1)?);
                edits.push(self.reads(norm, &[sum])?);
                edits.push(put(of(layer, Part::Feed), FEED, layer)?);
                edits.push(self.reads(of(layer, Part::Feed), &[norm])?);
                edits.push(put(of(layer, Part::FeedSum), ADD, 0)?);
                edits.push(self.reads(of(layer, Part::FeedSum), &[sum, of(layer, Part::Feed)])?);
            }
            edits.push(put(self.last_norm(position), NORM, 2 * self.layers)?);
            let last = self.input_of(self.layers, position);
            edits.push(self.reads(self.last_norm(position), &[last])?);
        }
        edits.push(put(self.scores(), SCORES, 0)?);
        let last = self.last_norm(self.positions - 1);
        edits.push(self.reads(self.scores(), &[last])?);
        Ok(edits)
    }
}
pub fn put(id: Id, label: &str, at: usize) -> Result<Edit, Error> {
    let body = Body::new(label, 1, &[(AT, Value::Uint(at as u64))])?;
    Ok(Edit::PutNode(id, body))
}
pub const fn options() -> Options {
    Options {
        operations: 1 << 24,
        workers: 1,
        // So that going back to an earlier graph is not free.
        remembered: 0,
        ..Options::DEFAULT
    }
}
fn bytes(row: &[f32]) -> Vec<u8> {
    row.iter().flat_map(|n| n.to_bits().to_le_bytes()).collect()
}
/// Rows of numbers. Every bit counts, also of zeros and of what is no number.
pub struct Rows;
impl Codec for Rows {
    type Value = Vec<f32>;
    fn version(&self) -> knotrail::Pin {
        knotrail::pin(b"binary32, little endian")
    }
    fn encode(&self, row: &Vec<f32>) -> Vec<u8> {
        bytes(row)
    }
    fn decode(&self, bytes: &[u8]) -> Option<Vec<f32>> {
        let (numbers, rest) = bytes.as_chunks::<4>();
        let numbers = numbers.iter().map(|b| f32::from_le_bytes(*b)).collect();
        rest.is_empty().then_some(numbers)
    }
}
/// The model's operations for the engine.
#[derive(Clone)]
pub struct Program {
    pub model: Arc<Model>,
    /// What every use depends on, except that of the audit.
    pub dependence: Dependence,
}
impl Program {
    fn answer(&self, call: &Call<'_, Vec<f32>>) -> Answer {
        let model = &self.model;
        let number = |name| match call.node.record.get(name) {
            Some(Value::Uint(n)) => Ok(n as usize),
            _ => Err(format!("no {name}")),
        };
        let rows = |role: &str| -> Result<Vec<&[f32]>, String> {
            let inputs = call.inputs.iter().filter(|i| i.edge.record.label == role);
            let rows = inputs.map(|i| i.value().map(Vec::as_slice));
            rows.collect::<Option<_>>()
                .ok_or("an input is missing".into())
        };
        let one = || match rows(READS)?[..] {
            [row] => Ok(row),
            _ => Err("this reads one row".to_string()),
        };
        match call.node.record.label {
            TOKEN => model.token(number(AT)?),
            PLACE => model.place(number(AT)?),
            ADD => model.add(&rows(READS)?),
            SUBTRACT => match rows(READS)?[..] {
                [a, b] => model.subtract([a, b]),
                _ => Err("this reads two rows".into()),
            },
            NORM => model.norm(number(AT)?, one()?),
            KEY => model.key(number(AT)?, one()?),
            VALUE => model.value(number(AT)?, one()?),
            ATTENTION => {
                let range = [number(FROM)?, number(POSITION)?];
                let (keys, values) = (rows(READS_KEY)?, rows(READS_VALUE)?);
                model.attention(number(AT)?, range, one()?.to_vec(), &keys, &values)
            }
            FEED => model.feed(number(AT)?, one()?),
            SCORES => model.scores(one()?),
            AUDIT => {
                let history = call.inputs.first().and_then(|input| input.history());
                Rows.decode(&history.ok_or("no history")?)
                    .ok_or("no row".into())
            }
            other => Err(format!("nothing is known about {other}")),
        }
    }
}
impl Operations for Program {
    type Value = Vec<f32>;
    type Error = String;
    fn version(&self) -> Pin {
        self.model.version()
    }
    fn identity(&self, row: &Vec<f32>) -> Pin {
        pin(&bytes(row))
    }
    /// A row of numbers is all that an operation can read of another, except
    /// for the audit. Safe, because the identity covers every bit of the row.
    fn dependence(&self, edge: &Outgoing<'_>, _: &Occurrence<'_>) -> Dependence {
        match edge.record.label {
            READS_HISTORY => Dependence::History,
            _ => self.dependence,
        }
    }
    fn size(&self, row: &Vec<f32>) -> usize {
        size_of::<Vec<f32>>() + 4 * row.capacity()
    }
    fn run(&self, call: Call<'_, Vec<f32>>) -> Answer {
        self.answer(&call)
    }
}
/// The same model without any graph: a loop over positions and layers. Gives
/// the scores and every row that a layer passes on.
pub fn straight(model: &Model, tokens: &[usize]) -> Result<Straight, String> {
    let layers = model.shape().is_local.len();
    let mut kept: Vec<[Vec<Vec<f32>>; 2]> = vec![Default::default(); layers];
    let mut out = Straight::default();
    for (position, token) in tokens.iter().enumerate() {
        let mut row = model.add(&[&model.token(*token)?, &model.place(position)?])?;
        for (layer, [keys, values]) in kept.iter_mut().enumerate() {
            let normed = model.norm(2 * layer, &row)?;
            let from = model.sees_from(layer, position);
            let seen_keys: Vec<&[f32]> = keys[from..].iter().map(Vec::as_slice).collect();
            let seen_values: Vec<&[f32]> = values[from..].iter().map(Vec::as_slice).collect();
            let range = [from, position];
            let mixed = model.attention(layer, range, normed.clone(), &seen_keys, &seen_values)?;
            keys.push(model.key(layer, &normed)?);
            values.push(model.value(layer, &normed)?);
            row = model.add(&[&row, &mixed])?;
            out.attention_sums.push(row.clone());
            let fed = model.feed(layer, &model.norm(2 * layer + 1, &row)?)?;
            row = model.add(&[&row, &fed])?;
            out.feed_sums.push(row.clone());
        }
        let last = model.norm(2 * layers, &row)?;
        if position + 1 == tokens.len() {
            out.scores = model.scores(&last)?;
        }
    }
    Ok(out)
}
/// Rows by position and then layer.
#[derive(Default)]
pub struct Straight {
    pub attention_sums: Vec<Vec<f32>>,
    pub feed_sums: Vec<Vec<f32>>,
    pub scores: Vec<f32>,
}
