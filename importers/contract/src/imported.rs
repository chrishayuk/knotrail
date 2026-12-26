//! Reading an imported graph back.
use crate::{
    identity::{PROGRAM, SOURCE},
    names::{label, property, role},
};
use knotrail::{
    ordered2::{Graph, Occurrence, Value},
    snapshot::{Error, Id, Pin},
};

/// Read a list that [`crate::Attribute::uints`] wrote.
pub fn uints(bytes: &[u8]) -> Option<Vec<u64>> {
    let (words, rest) = bytes.as_chunks();
    let words = words.iter().map(|word| u64::from_le_bytes(*word));
    rest.is_empty().then(|| words.collect())
}
fn text<'a>(node: &Occurrence<'a>, name: &str) -> Option<&'a str> {
    match node.record.get(name)? {
        Value::Text(text) => Some(text),
        _ => None,
    }
}
fn uint(node: &Occurrence<'_>, name: &str) -> Option<u64> {
    match node.record.get(name)? {
        Value::Uint(n) => Some(n),
        _ => None,
    }
}
/// What an occurrence stands for.
#[derive(Clone, Debug, PartialEq)]
pub enum Part<'a> {
    /// Where the graph came from.
    Source,
    /// Bytes outside the graph.
    Segment(SegmentAt<'a>),
    /// A typed range of a segment.
    Tensor(TensorAt<'a>),
    /// The numerical contract.
    Program,
    /// A declared operation. Its properties are in the format's own terms.
    Operation,
}
/// Where a segment is and what it must contain.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SegmentAt<'a> {
    /// Name in the source.
    pub name: &'a str,
    /// Location relative to the source.
    pub path: &'a str,
    /// Digest of all of its bytes. This crate never checks it.
    pub digest: Pin,
    /// Length of all of its bytes.
    pub len: u64,
}
/// Where a tensor is within its segment.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TensorAt<'a> {
    /// Name in the source.
    pub name: &'a str,
    /// Element type as the format names it.
    pub element: &'a str,
    /// Extents.
    pub shape: Vec<u64>,
    /// First byte, counted from the start of the segment.
    pub offset: u64,
    /// Length in bytes.
    pub len: u64,
}
impl<'a> Part<'a> {
    /// Recognise an occurrence, or None if no importer declared it like this.
    pub fn of(node: &Occurrence<'a>) -> Option<Self> {
        Some(match node.record.label {
            label::SOURCE => Self::Source,
            label::PROGRAM => Self::Program,
            label::OPERATION => Self::Operation,
            label::SEGMENT => {
                let Value::Resource(digest, len) = node.record.get(property::BYTES)? else {
                    return None;
                };
                Self::Segment(SegmentAt {
                    name: text(node, property::NAME)?,
                    path: text(node, property::PATH)?,
                    digest,
                    len,
                })
            }
            label::TENSOR => {
                let Value::Bytes(shape) = node.record.get(property::SHAPE)? else {
                    return None;
                };
                Self::Tensor(TensorAt {
                    name: text(node, property::NAME)?,
                    element: text(node, property::ELEMENT)?,
                    shape: uints(shape)?,
                    offset: uint(node, property::OFFSET)?,
                    len: uint(node, property::LENGTH)?,
                })
            }
            _ => return None,
        })
    }
}
/// An imported graph. Without a program it is only a catalogue.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Imported<'a> {
    /// Name of the external format.
    pub format: &'a str,
    /// The declared computation, if there is one.
    pub program: Option<Program<'a>>,
}
/// A declared computation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Program<'a> {
    /// How numbers must be computed.
    pub contract: &'a str,
    /// The operation whose result is wanted.
    pub output: Id,
}
impl<'a> Imported<'a> {
    /// Look at what a graph declares.
    pub fn open(graph: &Graph<'a>) -> Result<Self, Error> {
        let source = graph.get(SOURCE)?;
        let format = text(&source, property::FORMAT).ok_or(Error::Invalid)?;
        let program = match graph.get(PROGRAM) {
            Ok(node) => Some(Program::read(graph, &node)?),
            Err(Error::Missing) => None,
            Err(e) => return Err(e),
        };
        Ok(Self { format, program })
    }
}
impl<'a> Program<'a> {
    fn read(graph: &Graph<'a>, node: &Occurrence<'a>) -> Result<Self, Error> {
        let row = graph.row(node.id)?;
        let [output] = row.uses() else {
            return Err(Error::Invalid);
        };
        let contract = text(node, property::CONTRACT);
        match contract.filter(|_| output.record.label == role::OUTPUT) {
            Some(contract) => Ok(Self {
                contract,
                output: output.target,
            }),
            None => Err(Error::Invalid),
        }
    }
}
