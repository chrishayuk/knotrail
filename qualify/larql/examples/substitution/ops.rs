//! The model's operations, with three that can take the place of a feed-forward
//! block. Everything that knows about the model is here and in the crate, and
//! nothing of it is in the engine.
use crate::{
    model::{Backend, Model},
    program::{Program, Rows, TOKEN},
    weights,
};
use knotrail::{
    compute::{Call, Codec, Dependence, Operations},
    ordered2::{Occurrence, Outgoing, Value},
    snapshot::{pin, Pin},
};
use std::{
    collections::BTreeMap,
    error::Error,
    path::Path,
    sync::{Arc, RwLock},
};

/// The norm and the feed-forward part of a layer in one operation.
pub const FUSED: &str = "FusedFeed";
/// The same with fewer hidden units.
pub const SMALL: &str = "SmallFeed";
/// What the block gave for each input it has met, and for any other input
/// what it gave for the nearest one. Wrong on purpose.
pub const TABLE: &str = "TableFeed";
/// The layer that an operation stands in for.
pub const AT: &str = "at";
/// The table or the weights that an operation needs, by digest and length.
pub const HELD: &str = "held";
/// Changes whenever one of the operations here does.
const VERSION: &[u8] = b"knotrail/qualify/larql/substitution/1";

/// Outputs of a block by the bits of its input.
#[derive(Default)]
pub struct Table(BTreeMap<Vec<u8>, [Vec<f32>; 2]>);
impl Table {
    pub fn learn(&mut self, input: &[f32], output: &[f32]) {
        let pair = [input.to_vec(), output.to_vec()];
        self.0.insert(Rows.encode(&pair[0]), pair);
    }
    pub fn len(&self) -> usize {
        self.0.len()
    }
    fn bytes(&self) -> Vec<u8> {
        let rows = self.0.values().flatten();
        rows.flat_map(|row| Rows.encode(row)).collect()
    }
    fn answer(&self, input: &Vec<f32>) -> Result<Vec<f32>, String> {
        if let Some([_, output]) = self.0.get(&Rows.encode(input)) {
            return Ok(output.clone());
        }
        let apart = |known: &[f32]| -> f64 {
            let pairs = known.iter().zip(input);
            pairs.map(|(a, b)| f64::from(a - b).powi(2)).sum()
        };
        let pairs = self.0.values();
        let nearest = pairs.min_by(|a, b| apart(&a[0]).total_cmp(&apart(&b[0])));
        let [_, output] = nearest.ok_or("an empty table")?;
        Ok(output.clone())
    }
}
/// What graphs name and this program holds.
#[derive(Default)]
pub struct Held {
    tables: BTreeMap<Pin, Arc<Table>>,
    models: BTreeMap<Pin, Arc<Model>>,
}
pub type Shelf = Arc<RwLock<Held>>;
/// How a graph names something held: its digest and its length.
pub type Name = (Pin, u64);

fn named(bytes: &[u8]) -> Name {
    (pin(bytes), bytes.len() as u64)
}
fn poisoned(_: impl Sized) -> String {
    "the shelf is poisoned".into()
}
pub fn hold_table(shelf: &Shelf, table: Table) -> Result<Name, String> {
    let name = named(&table.bytes());
    let mut held = shelf.write().map_err(poisoned)?;
    held.tables.insert(name.0, Arc::new(table));
    Ok(name)
}
/// A smaller feed-forward part.
#[derive(Clone, Copy, Debug)]
pub struct Small {
    /// How many hidden units stay: those whose weights are largest, going in
    /// times going out.
    pub kept: usize,
    /// Whether each weight is kept in 16 bits instead of 32.
    pub is_coarse: bool,
}
/// Round each number to one of 65,535 steps between the largest and its
/// opposite, and write the step and the levels.
fn coarse(row: &mut [f32], bytes: &mut Vec<u8>) {
    let most = row.iter().fold(0.0, |most: f32, n| most.max(n.abs()));
    let step = most / f32::from(i16::MAX);
    bytes.extend(step.to_le_bytes());
    for n in row {
        let level = match step > 0.0 {
            true => (*n / step).round() as i16,
            false => 0,
        };
        bytes.extend(level.to_le_bytes());
        *n = f32::from(level) * step;
    }
}
/// The feed-forward part of one layer, made smaller. The other parts of the
/// model that comes out are never asked for.
pub fn hold_small(
    shelf: &Shelf,
    checkpoint: &Path,
    backend: Backend,
    layer: usize,
    small: Small,
) -> Result<Name, Box<dyn Error>> {
    let (mut all, _) = weights::read(checkpoint)?;
    let (hidden, inner) = (all.shape.hidden, all.shape.inner);
    let part = all.layers.get_mut(layer).ok_or("no such layer")?;
    let length = |row: &mut dyn Iterator<Item = f32>| -> f64 {
        row.map(|n| f64::from(n).powi(2)).sum::<f64>().sqrt()
    };
    let weight = |unit: usize| {
        let mut up = part.up[unit * hidden..][..hidden].iter().copied();
        let mut down = (0..hidden).map(|row| part.down[row * inner + unit]);
        length(&mut up) * length(&mut down)
    };
    let weights: Vec<f64> = (0..inner).map(weight).collect();
    let mut units: Vec<usize> = (0..inner).collect();
    units.sort_by(|a, b| weights[*b].total_cmp(&weights[*a]).then(a.cmp(b)));
    units.truncate(small.kept);
    units.sort_unstable();
    let up = units.iter().flat_map(|u| &part.up[u * hidden..][..hidden]);
    let up: Vec<f32> = up.copied().collect();
    let up_bias: Vec<f32> = units.iter().map(|u| part.up_bias[*u]).collect();
    let down = (0..hidden).flat_map(|row| units.iter().map(move |u| row * inner + u));
    let down: Vec<f32> = down.map(|at| part.down[at]).collect();
    let mut rows = [up, up_bias, down, part.down_bias.clone()];
    let mut bytes = vec![];
    for row in &mut rows {
        match small.is_coarse {
            true => coarse(row, &mut bytes),
            false => bytes.extend(Rows.encode(row)),
        }
    }
    let [up, up_bias, down, down_bias] = rows;
    (part.up, part.up_bias) = (up, up_bias);
    (part.down, part.down_bias) = (down, down_bias);
    all.shape.inner = units.len();
    (all.tokens, all.places) = (vec![], vec![]);
    let name = named(&bytes);
    let model = Model::new(all, &bytes, backend);
    let mut held = shelf.write().map_err(poisoned)?;
    held.models.insert(name.0, Arc::new(model));
    Ok(name)
}
/// The model's operations and the replacements.
#[derive(Clone)]
pub struct Wider {
    pub program: Program,
    pub shelf: Shelf,
}
impl Operations for Wider {
    type Value = Vec<f32>;
    type Error = String;
    /// Tables and pruned weights are named by the declarations that use them,
    /// so they need not be covered here.
    fn version(&self) -> Pin {
        pin(&[&self.program.version()[..], VERSION].concat())
    }
    fn identity(&self, row: &Vec<f32>) -> Pin {
        self.program.identity(row)
    }
    fn dependence(&self, edge: &Outgoing<'_>, target: &Occurrence<'_>) -> Dependence {
        self.program.dependence(edge, target)
    }
    fn size(&self, row: &Vec<f32>) -> usize {
        self.program.size(row)
    }
    fn run(&self, call: Call<'_, Vec<f32>>) -> Result<Vec<f32>, String> {
        let (record, inputs) = (call.node.record, call.inputs);
        let layer = || match record.get(AT) {
            Some(Value::Uint(layer)) => Ok(layer as usize),
            _ => Err(format!("no {AT}")),
        };
        let held = || match record.get(HELD) {
            Some(Value::Resource(name, _)) => Ok(name),
            _ => Err(format!("no {HELD}")),
        };
        let one = || match inputs {
            [input] => input.value().ok_or("an input is missing".to_string()),
            _ => Err("this reads one row".into()),
        };
        let model = &self.program.model;
        let normed = || model.norm(2 * layer()? + 1, one()?);
        match record.label {
            // A row supplied for a token stands for the token.
            TOKEN => match call.observed {
                Some(row) => Ok(row.clone()),
                None => self.program.run(call),
            },
            FUSED => model.feed(layer()?, &normed()?),
            SMALL => {
                let shelf = self.shelf.read().map_err(poisoned)?;
                let small = shelf.models.get(&held()?).ok_or("weights not held")?;
                small.feed(layer()?, &normed()?)
            }
            TABLE => {
                let shelf = self.shelf.read().map_err(poisoned)?;
                let table = shelf.tables.get(&held()?).ok_or("a table not held")?;
                table.answer(one()?)
            }
            _ => self.program.run(call),
        }
    }
}
