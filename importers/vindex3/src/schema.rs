//! The metadata as stored. Unknown fields are refused, or kept so that they can
//! be reported.
use knotrail::snapshot::Pin;
use serde::{
    de::{Error, IgnoredAny, MapAccess, Visitor},
    Deserialize, Deserializer,
};
use serde_json::Value;
use std::{collections::BTreeMap, fmt, marker::PhantomData};

/// A JSON object in which a repeated name is an error. Readers disagree on
/// which of two values counts.
#[derive(Clone, Debug, PartialEq)]
pub struct Unique<V>(pub BTreeMap<String, V>);
impl<'de, V: Deserialize<'de>> Deserialize<'de> for Unique<V> {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct Names<V>(PhantomData<V>);
        impl<'de, V: Deserialize<'de>> Visitor<'de> for Names<V> {
            type Value = Unique<V>;
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("an object without repeated names")
            }
            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Unique<V>, A::Error> {
                let mut all = BTreeMap::new();
                while let Some((name, value)) = map.next_entry::<String, V>()? {
                    if all.contains_key(&name) {
                        return Err(A::Error::custom(format!("{name} is given twice")));
                    }
                    all.insert(name, value);
                }
                Ok(Unique(all))
            }
        }
        d.deserialize_map(Names(PhantomData))
    }
}
/// A digest written as 64 hexadecimal digits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Digest(pub Pin);
impl<'de> Deserialize<'de> for Digest {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let text = String::deserialize(d)?;
        let digit = |b: &u8| (*b as char).to_digit(16).map(|n| n as u8);
        let digits: Option<Vec<u8>> = text.bytes().map(|b| digit(&b)).collect();
        let bytes = digits.map(|d| {
            d.chunks(2)
                .map(|p| p.iter().fold(0, |n, d| n << 4 | d))
                .collect()
        });
        let pin = bytes
            .filter(|_| text.len() == 2 * size_of::<Pin>())
            .and_then(|bytes: Vec<u8>| bytes.try_into().ok());
        pin.map(Self)
            .ok_or_else(|| D::Error::custom("expected a 64-digit digest"))
    }
}

/// `index.json`.
#[derive(Deserialize)]
pub struct Index {
    pub version: u32,
    pub system_graph: String,
    pub system_graph_sha256: Option<Digest>,
    pub representations: Unique<Representation>,
    /// Descriptions, and whatever a later version adds.
    #[serde(flatten)]
    pub rest: BTreeMap<String, Value>,
}
/// Where one encoding of one object is stored.
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Representation {
    pub object: String,
    pub encoding: String,
    pub segment: String,
    pub tensor_count: u64,
    pub payload_bytes: u64,
    pub payload_sha256: Digest,
    pub segment_sha256: Digest,
    pub compiled_from: Option<String>,
    /// How to decode it.
    pub codec: Option<Value>,
    pub source_representation_digest: Option<Digest>,
    /// How it was made.
    pub encoder: Option<Value>,
}
/// `system_graph.json`.
#[derive(Deserialize)]
pub struct SystemGraph {
    pub schema: u32,
    pub objects: Vec<Object>,
    /// What a reader must understand to use the container at all.
    pub required_semantics: Option<String>,
    pub admission: Option<Admission>,
    #[serde(flatten)]
    pub rest: BTreeMap<String, Value>,
}
#[derive(Deserialize)]
pub struct Object {
    pub id: String,
    pub representations: Vec<Encoding>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Encoding {
    pub encoding: String,
    pub fidelity: Option<String>,
}
/// The experimental declaration of a program.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Admission {
    pub format: String,
    pub format_version: u32,
    pub checkpoint_id: String,
    pub config: Config,
    pub vocab: Vocabulary,
    pub arrays: Unique<IgnoredAny>,
    pub data: Unique<IgnoredAny>,
    /// Covered by the digest of the whole file.
    #[serde(rename = "provenance")]
    pub _provenance: IgnoredAny,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    pub requires: Vec<String>,
    pub policies: Unique<Option<IgnoredAny>>,
    pub tensor_rows: TensorRows,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Vocabulary {
    pub file: String,
    pub sha256: Digest,
    /// Number of entries, not bytes.
    pub size: u64,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TensorRows {
    pub program: Program,
    pub segments: Unique<Representation>,
    pub codec_sha256: Option<Digest>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Program {
    pub nodes: Vec<Node>,
    pub output: u32,
    pub policy: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Node {
    pub id: u32,
    pub inputs: Vec<u32>,
    pub op: Unique<Value>,
}
/// The start of a segment file.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Header {
    pub schema: u32,
    pub representation: String,
    pub tensors: Vec<Tensor>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Tensor {
    pub name: String,
    pub dtype: String,
    pub shape: Vec<u64>,
    pub offset: u64,
    pub len: u64,
}
