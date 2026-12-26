//! The experimental `tensor-rows/1` program declaration.
use crate::{
    refusal::{agree, known, Refusal},
    schema::{Admission, Digest, Index, Node},
};
use knotrail_import::{Attribute, Attributes, Operation, Steps};
use serde_json::Value;
use std::collections::BTreeMap;

pub const SEMANTICS: &str = "tensor-rows/1";
const CHECKPOINT: (&str, u32) = ("qlm-fblock-checkpoint", 3);
/// The only operation attribute that names a tensor.
const TENSOR_KEY: &str = "key";

/// What the program carries besides its operations.
mod attribute {
    pub const CHECKPOINT: &str = "checkpoint";
    pub const CODEC: &str = "codec";
    pub const VOCABULARY: &str = "vocabulary";
    pub const VOCABULARY_SIZE: &str = "vocabulary_size";
}
/// Turn the declaration into steps. Tensors are looked up by name and must be
/// unambiguous.
pub fn steps(
    admission: &Admission,
    index: &Index,
    tensors: &BTreeMap<&str, Option<usize>>,
) -> Result<Steps, Refusal> {
    let (format, version) = CHECKPOINT;
    let is_known = admission.format == format && admission.format_version == version;
    known(is_known, format!("checkpoint {}", admission.format))?;
    let config = &admission.config;
    known(config.requires == [SEMANTICS], "what the program requires")?;
    let policy = config
        .policies
        .0
        .iter()
        .find(|(_, policy)| policy.is_some());
    if let Some((name, _)) = policy {
        return Err(Refusal::Unsupported(format!("policy {name}")));
    }
    let extra = admission.arrays.0.keys().chain(admission.data.0.keys());
    if let Some(name) = extra.into_iter().next() {
        return Err(Refusal::Unsupported(format!("array {name}")));
    }
    let rows = &config.tensor_rows;
    let is_same = rows.segments == index.representations;
    agree(is_same, "segments of the program and of the index")?;
    let program = &rows.program;
    let operations = program.nodes.iter().map(|node| operation(node, tensors));
    let digest = |Digest(pin): Digest| Attribute::Bytes(pin.into());
    let vocabulary = &admission.vocab;
    let checkpoint = Attribute::Text(admission.checkpoint_id.clone());
    let mut attributes = Attributes::from([
        (attribute::CHECKPOINT.into(), checkpoint),
        (attribute::VOCABULARY.into(), digest(vocabulary.sha256)),
        (
            attribute::VOCABULARY_SIZE.into(),
            Attribute::Uint(vocabulary.size),
        ),
    ]);
    let codec = rows.codec_sha256.map(digest);
    attributes.extend(codec.map(|codec| (attribute::CODEC.into(), codec)));
    Ok(Steps {
        contract: program.policy.clone(),
        output: program.output,
        operations: operations.collect::<Result<_, _>>()?,
        attributes,
    })
}
fn operation(node: &Node, tensors: &BTreeMap<&str, Option<usize>>) -> Result<Operation, Refusal> {
    let id = node.id;
    let is_ordered = node.inputs.iter().all(|input| *input < id);
    agree(is_ordered, format!("operation {id} reads a later one"))?;
    let mut attributes = Attributes::new();
    let mut used = vec![];
    for (name, value) in &node.op.0 {
        if name != TENSOR_KEY {
            attributes.insert(name.clone(), self::value(id, name, value)?);
            continue;
        }
        let key = value.as_str();
        let key = key.ok_or_else(|| Refusal::Unsupported(format!("tensor of operation {id}")))?;
        match tensors.get(key) {
            Some(Some(tensor)) => used.push((name.clone(), *tensor)),
            Some(None) => return Err(Refusal::Inconsistent(format!("two tensors named {key}"))),
            None => return Err(Refusal::Inconsistent(format!("no tensor named {key}"))),
        }
    }
    Ok(Operation {
        id,
        attributes,
        operands: node.inputs.clone(),
        tensors: used,
    })
}
/// Keep a parameter as it is, or refuse. None is dropped or rounded.
fn value(id: u32, name: &str, value: &Value) -> Result<Attribute, Refusal> {
    let list = |list: &Vec<Value>| {
        let words: Option<Vec<u64>> = list.iter().map(Value::as_u64).collect();
        words.map(|words| Attribute::uints(&words))
    };
    let kept = match value {
        Value::Bool(v) => Some(Attribute::Bool(*v)),
        Value::String(v) => Some(Attribute::Text(v.clone())),
        Value::Number(n) => (n.as_u64().map(Attribute::Uint))
            .or_else(|| n.as_i64().map(Attribute::Int))
            .or_else(|| n.as_f64().map(Attribute::Float)),
        Value::Array(v) => list(v),
        Value::Null | Value::Object(_) => None,
    };
    kept.ok_or_else(|| Refusal::Unsupported(format!("attribute {name} of operation {id}")))
}
