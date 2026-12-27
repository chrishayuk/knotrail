//! A provider that can run the tiny container.
use crate::support::{floats, CONTRACT};
use knotrail::{
    compute::{Call, Operations, Options},
    ordered2::{Occurrence, Outgoing, Value as Property},
    snapshot::{pin, Pin},
};
use knotrail_import::{Model, Part, Provider};
use std::{
    collections::BTreeMap,
    fs,
    io::{Read, Seek, SeekFrom},
    path::{Path, PathBuf},
};

pub const LIMITS: Options = Options {
    operations: 1 << 10,
    workers: 1,
    remembered: 1 << 20,
    ..Options::DEFAULT
};
/// What operations pass on.
#[derive(Clone, Debug, PartialEq)]
pub enum Held {
    /// Which row to look up.
    Row(usize),
    File(PathBuf),
    Range(PathBuf, u64, u64),
    Vector(Vec<f32>),
}
/// Runs the fixture. Files are found by digest, never by name.
#[derive(Clone)]
pub struct Small {
    pub files: BTreeMap<Pin, PathBuf>,
    pub contract: &'static str,
}
impl Small {
    pub fn new(models: &[(&Model, &Path)]) -> Self {
        let all = models.iter().flat_map(|(model, root)| {
            let segments = model.segments.iter();
            segments.map(|segment| (segment.digest, root.join(&segment.path)))
        });
        Self {
            files: all.collect(),
            contract: CONTRACT,
        }
    }
}
fn kind<'a>(node: &Occurrence<'a>) -> Option<&'a str> {
    match node.record.get("op")? {
        Property::Text(kind) => Some(kind),
        _ => None,
    }
}
fn read(from: &Held, skip: usize, count: usize) -> Result<Vec<f32>, String> {
    let Held::Range(path, offset, len) = from else {
        return Err("expected a tensor".into());
    };
    if ((skip + count) * size_of::<f32>()) as u64 > *len {
        return Err("no such row".into());
    }
    let start = offset + (skip * size_of::<f32>()) as u64;
    let mut bytes = vec![0; count * size_of::<f32>()];
    let mut file = fs::File::open(path).map_err(|e| e.to_string())?;
    file.seek(SeekFrom::Start(start))
        .map_err(|e| e.to_string())?;
    file.read_exact(&mut bytes).map_err(|e| e.to_string())?;
    let words = bytes.as_chunks().0.iter();
    Ok(words.map(|word| f32::from_le_bytes(*word)).collect())
}
const WIDTH: usize = 2;
impl Operations for Small {
    type Value = Held;
    type Error = String;
    fn version(&self) -> Pin {
        pin(self.contract.as_bytes())
    }
    fn identity(&self, value: &Held) -> Pin {
        match value {
            Held::Vector(values) => pin(&floats(values)),
            other => pin(format!("{other:?}").as_bytes()),
        }
    }
    fn cost(&self, call: &Call<'_, Held>) -> u64 {
        let tensors = call.inputs.iter().filter_map(|input| match input.value() {
            Some(Held::Range(_, _, len)) => Some(*len),
            _ => None,
        });
        tensors.sum()
    }
    fn run(&self, call: Call<'_, Held>) -> Result<Held, String> {
        match Part::of(&call.node) {
            Some(Part::Segment(segment)) => {
                let file = self.files.get(&segment.digest);
                return file
                    .cloned()
                    .map(Held::File)
                    .ok_or("unknown segment".into());
            }
            Some(Part::Tensor(tensor)) => {
                return match call.inputs[0].value() {
                    Some(Held::File(path)) => {
                        Ok(Held::Range(path.clone(), tensor.offset, tensor.len))
                    }
                    _ => Err("expected a segment".into()),
                }
            }
            Some(Part::Operation) => {}
            _ => return Err("not something that runs".into()),
        }
        let held: Vec<&Held> = call.inputs.iter().filter_map(|i| i.value()).collect();
        let vector = |held: &Held| match held {
            Held::Vector(values) => Ok(values.clone()),
            _ => Err("expected numbers".to_string()),
        };
        Ok(Held::Vector(match kind(&call.node) {
            Some("lookup") => {
                let Some(Held::Row(row)) = call.observed else {
                    return Err("which row?".into());
                };
                read(held[0], row * WIDTH, WIDTH)?
            }
            Some("add") => {
                let mut sum = vec![0.0; WIDTH];
                for held in held {
                    let values = vector(held)?;
                    sum.iter_mut().zip(values).for_each(|(sum, v)| *sum += v);
                }
                sum
            }
            Some("scale") => {
                let Some(Property::Float(by)) = call.node.record.get("value") else {
                    return Err("scale by what?".into());
                };
                vector(held[0])?.iter().map(|v| v * by as f32).collect()
            }
            Some("express") => {
                let (values, matrix) = (vector(held[0])?, read(held[1], 0, WIDTH * WIDTH)?);
                let rows = matrix.chunks(WIDTH);
                rows.map(|row| row.iter().zip(&values).map(|(a, b)| a * b).sum())
                    .collect()
            }
            _ => return Err("unknown operation".into()),
        }))
    }
}
impl Provider for Small {
    fn follows(&self, contract: &str) -> bool {
        contract == self.contract
    }
    fn supports(&self, node: &Occurrence<'_>, uses: &[Outgoing<'_>]) -> Result<(), String> {
        let (arity, allowed): (_, &[&str]) = match kind(node) {
            Some("lookup") => (Some(1), &["op"]),
            Some("add") => (None, &["op"]),
            Some("scale") => (Some(1), &["op", "value"]),
            Some("express") => (Some(2), &["op"]),
            other => return Err(format!("no {other:?}")),
        };
        if arity.is_some_and(|arity| arity != uses.len()) {
            return Err(format!("{} inputs", uses.len()));
        }
        let unknown = node
            .record
            .properties()
            .find(|(name, _)| !allowed.contains(name));
        unknown.map_or(Ok(()), |(name, _)| Err(format!("attribute {name}")))
    }
}
