//! A VINDEX3 directory.
use crate::{
    program,
    refusal::{agree, known, Refusal},
    schema::{Digest, Index, Representation, Strict, SystemGraph},
    segment, FORMAT,
};
use knotrail::snapshot::{pin, Pin};
use knotrail_import::{Attribute, Attributes, Model, Segment, Tensor};
use serde::de::DeserializeOwned;
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
};

const INDEX: &str = "index.json";
const VERSION: u32 = 4;
const GRAPH_SCHEMA: u32 = 6;
/// Index fields that only describe. Profiles choose among representations, and
/// every representation is imported.
const DESCRIPTIVE: &[&str] = &[
    "model",
    "family",
    "hidden_size",
    "num_layers",
    "profiles",
    "segments",
];
/// The architecture in the format's own terms. This crate does not turn it
/// into operations.
const ARCHITECTURE: &str = "components";
const SYSTEM_EDGES: &str = "edges";
/// Before the name of a field that an object has and this crate does not read.
const OBJECTS: &str = "objects";
/// Later versions mark what a reader must understand like this.
const REQUIRED: &str = "required";
/// Index fields that name another file of the container.
const COMPANIONS: &[&str] = &[
    "moe_manifest",
    "auxiliary_references",
    "representation_attestations",
    "weight_patches",
];
/// What source and segments carry in the graph.
mod attribute {
    pub const INDEX: &str = "index";
    pub const SYSTEM_GRAPH: &str = "system_graph";
    pub const UNINTERPRETED: &str = "uninterpreted";
    pub const OBJECT: &str = "object";
    pub const ENCODING: &str = "encoding";
    pub const FIDELITY: &str = "fidelity";
    pub const CODEC: &str = "codec";
    pub const ENCODER: &str = "encoder";
    pub const COMPILED_FROM: &str = "compiled_from";
    pub const COMPILED_FROM_DIGEST: &str = "compiled_from_digest";
}

/// A container whose metadata and segment headers are consistent.
#[derive(Clone, Debug)]
pub struct Container {
    root: PathBuf,
    model: Model,
    stored: Vec<Representation>,
    /// Smaller files and the digests they must have.
    vocabulary: Option<(PathBuf, Digest)>,
}
fn json<T: DeserializeOwned>(path: &Path) -> Result<(T, Pin, u64), Refusal> {
    let bytes = segment::metadata(path)?;
    let parsed = serde_json::from_slice(&bytes);
    let parsed = parsed.map_err(|e| Refusal::Json(path.into(), e))?;
    Ok((parsed, pin(&bytes), bytes.len() as u64))
}
impl Container {
    /// Read the metadata and every segment header. This does not read weights.
    pub fn open(root: impl Into<PathBuf>) -> Result<Self, Refusal> {
        let root = root.into();
        let (index, index_pin, index_len) = json::<Index>(&root.join(INDEX))?;
        known(
            index.version == VERSION,
            format!("index version {}", index.version),
        )?;
        let path = segment::inside(&root, &index.system_graph)?;
        let (graph, graph_pin, graph_len) = json::<SystemGraph>(&path)?;
        let expected = index.system_graph_sha256;
        if expected.is_some_and(|Digest(expected)| expected != graph_pin) {
            return Err(Refusal::Digest(path));
        }
        known(
            graph.schema == GRAPH_SCHEMA,
            format!("system graph {}", graph.schema),
        )?;
        let objects = graph.objects.iter().flat_map(|object| object.rest.0.keys());
        let required = graph
            .rest
            .0
            .keys()
            .chain(index.rest.0.keys())
            .chain(objects);
        if let Some(name) = required.into_iter().find(|name| name.starts_with(REQUIRED)) {
            return Err(Refusal::Unsupported(name.clone()));
        }
        let semantics = graph.required_semantics.as_deref();
        let is_known = semantics.is_none_or(|name| name == program::SEMANTICS);
        known(is_known, "required semantics")?;
        let is_declared = semantics.is_some() == graph.admission.is_some();
        agree(is_declared, "a program and what it requires come together")?;

        let mut attributes = Attributes::from([
            (
                attribute::INDEX.into(),
                Attribute::Resource(index_pin, index_len),
            ),
            (
                attribute::SYSTEM_GRAPH.into(),
                Attribute::Resource(graph_pin, graph_len),
            ),
        ]);
        let mut left = uninterpreted(&index, &graph);
        if graph.admission.is_some() {
            // A computation must not rest on something nobody looked at.
            left.retain(|name| *name != ARCHITECTURE);
            if let Some(name) = left.first() {
                return Err(Refusal::Unsupported(format!("{name} next to a program")));
            }
        }
        for name in COMPANIONS {
            if let Some(file) = index.rest.0.get(*name).and_then(|file| file.0.as_str()) {
                let bytes = segment::metadata(&segment::inside(&root, file)?)?;
                let file = Attribute::Resource(pin(&bytes), bytes.len() as u64);
                attributes.insert((*name).into(), file);
            }
        }
        if !left.is_empty() {
            let left = Attribute::Text(left.join(" "));
            attributes.insert(attribute::UNINTERPRETED.into(), left);
        }
        let mut container = Self {
            model: Model {
                format: FORMAT.into(),
                attributes,
                segments: vec![],
                tensors: vec![],
                program: None,
            },
            stored: vec![],
            vocabulary: None,
            root,
        };
        container.segments(&index, &graph)?;
        if let Some(admission) = &graph.admission {
            let steps = program::steps(admission, &index, &container.names())?;
            container.model.program = Some(steps);
            let path = segment::inside(&container.root, &admission.vocab.file)?;
            container.vocabulary = Some((path, admission.vocab.sha256));
        }
        // Whatever cannot become a graph is refused here and not later.
        container.model.edits()?;
        Ok(container)
    }
    fn segments(&mut self, index: &Index, graph: &SystemGraph) -> Result<(), Refusal> {
        let mut declared = BTreeMap::new();
        for object in &graph.objects {
            for encoding in &object.representations {
                // Both parts, because joined names can be cut in two ways.
                let key = (object.id.as_str(), encoding.encoding.as_str());
                let is_new = declared.insert(key, encoding.fidelity.as_ref()).is_none();
                agree(is_new, format!("{} is declared twice", object.id))?;
            }
        }
        for (key, stored) in &index.representations.0 {
            let name = format!("{}@{}", stored.object, stored.encoding);
            agree(name == *key, format!("name of representation {key}"))?;
            let fidelity = declared.remove(&(stored.object.as_str(), stored.encoding.as_str()));
            let undeclared = || Refusal::Inconsistent(format!("{key} is not declared"));
            let fidelity = fidelity.ok_or_else(undeclared)?;
            let checked = segment::check(&self.root, key, stored)?;
            let at = self.model.segments.len();
            self.model.segments.push(Segment {
                name: key.clone(),
                path: stored.segment.clone(),
                digest: stored.segment_sha256.0,
                len: checked.len,
                attributes: decoding(stored, fidelity),
            });
            let tensors = checked.tensors.into_iter().map(|tensor| Tensor {
                segment: at,
                name: tensor.name,
                element: tensor.dtype,
                shape: tensor.shape,
                offset: tensor.offset,
                len: tensor.len,
            });
            self.model.tensors.extend(tensors);
            self.stored.push(stored.clone());
        }
        match declared.keys().next() {
            Some((object, encoding)) => Err(Refusal::Inconsistent(format!(
                "{object}@{encoding} is not stored"
            ))),
            None => Ok(()),
        }
    }
    /// Tensors by name, or None where the name is not unique.
    fn names(&self) -> BTreeMap<&str, Option<usize>> {
        let mut names = BTreeMap::new();
        for (at, tensor) in self.model.tensors.iter().enumerate() {
            let entry = names.entry(tensor.name.as_str());
            entry.and_modify(|at| *at = None).or_insert(Some(at));
        }
        names
    }
    /// What the container declares, ready to become a graph.
    pub fn model(&self) -> &Model {
        &self.model
    }
    /// Read all weights and compare them with the declared digests. Do this
    /// before running anything on them.
    pub fn verify(&self) -> Result<(), Refusal> {
        for stored in &self.stored {
            segment::verify(&self.root, stored)?;
        }
        match &self.vocabulary {
            Some((path, Digest(expected))) if pin(&segment::metadata(path)?) != *expected => {
                Err(Refusal::Digest(path.clone()))
            }
            _ => Ok(()),
        }
    }
}
/// Names of everything that could matter and that this crate does not read.
fn uninterpreted(index: &Index, graph: &SystemGraph) -> Vec<String> {
    let names = index.rest.0.keys();
    let names = names.filter(|name| !DESCRIPTIVE.contains(&name.as_str()));
    let has_edges = |value: &Strict| value.0.as_array().is_none_or(|e| !e.is_empty());
    let rest = graph.rest.0.iter();
    let rest = rest.filter(|(name, value)| *name != SYSTEM_EDGES || has_edges(value));
    let mut all: Vec<String> = names.chain(rest.map(|(name, _)| name)).cloned().collect();
    // What is said about one object, once for all objects that say it.
    let objects = graph.objects.iter().flat_map(|object| object.rest.0.keys());
    let objects: BTreeSet<String> = objects.map(|name| format!("{OBJECTS}.{name}")).collect();
    all.extend(objects);
    all
}
/// Everything that says how to read a segment or where it came from.
fn decoding(stored: &Representation, fidelity: Option<&String>) -> Attributes {
    let text = |value: &Strict| Attribute::Text(value.0.to_string());
    let digest = stored.source_representation_digest;
    let optional = [
        (attribute::FIDELITY, fidelity.cloned().map(Attribute::Text)),
        (attribute::CODEC, stored.codec.as_ref().map(text)),
        (attribute::ENCODER, stored.encoder.as_ref().map(text)),
        (
            attribute::COMPILED_FROM,
            stored.compiled_from.clone().map(Attribute::Text),
        ),
        (
            attribute::COMPILED_FROM_DIGEST,
            digest.map(|Digest(pin)| Attribute::Bytes(pin.into())),
        ),
    ];
    let mut all = Attributes::from([
        (
            attribute::OBJECT.into(),
            Attribute::Text(stored.object.clone()),
        ),
        (
            attribute::ENCODING.into(),
            Attribute::Text(stored.encoding.clone()),
        ),
    ]);
    let given = optional
        .into_iter()
        .filter_map(|(name, v)| Some((name.into(), v?)));
    all.extend(given);
    all
}
