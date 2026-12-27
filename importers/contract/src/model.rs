//! What an importer fills in, and the graph it becomes.
use crate::{
    identity::{
        operand_use, segment_id, tensor_id, tensor_use, MAX_OPERATION, MAX_USES, PROGRAM, SOURCE,
    },
    names::{label, property, role},
};
use knotrail::{
    ordered2::{Body, EdgeDecl, Edit, Value},
    snapshot::{Error, Id, Pin},
};
use std::collections::{BTreeMap, BTreeSet};

/// A value the format declares. Knotrail stores it and does not interpret it.
#[derive(Clone, Debug, PartialEq)]
pub enum Attribute {
    /// A truth value.
    Bool(bool),
    /// A signed integer.
    Int(i64),
    /// An unsigned integer.
    Uint(u64),
    /// A finite binary64 number.
    Float(f64),
    /// Text.
    Text(String),
    /// Bytes.
    Bytes(Vec<u8>),
    /// Digest and length of something kept elsewhere.
    Resource(Pin, u64),
}
impl Attribute {
    /// An ordered list. Read it back with [`crate::uints`].
    pub fn uints(list: &[u64]) -> Self {
        Self::Bytes(list.iter().flat_map(|n| n.to_le_bytes()).collect())
    }
    fn value(&self) -> Value<'_> {
        match self {
            Self::Bool(v) => Value::Bool(*v),
            Self::Int(v) => Value::Int(*v),
            Self::Uint(v) => Value::Uint(*v),
            Self::Float(v) => Value::Float(*v),
            Self::Text(v) => Value::Text(v),
            Self::Bytes(v) => Value::Bytes(v),
            Self::Resource(pin, len) => Value::Resource(*pin, *len),
        }
    }
}
/// Declared values by name.
pub type Attributes = BTreeMap<String, Attribute>;

/// Everything read from one source.
#[derive(Clone, Debug, PartialEq)]
pub struct Model {
    /// Name of the external format.
    pub format: String,
    /// Provenance: digests of the metadata read, and what was left alone.
    pub attributes: Attributes,
    /// Where the numbers are.
    pub segments: Vec<Segment>,
    /// What the numbers are.
    pub tensors: Vec<Tensor>,
    /// The computation, if the source declares one. Never guess it.
    pub program: Option<Steps>,
}
/// Bytes that stay where they are.
#[derive(Clone, Debug, PartialEq)]
pub struct Segment {
    /// Unique name.
    pub name: String,
    /// Location relative to the source.
    pub path: String,
    /// Digest of all of its bytes.
    pub digest: Pin,
    /// Length of all of its bytes.
    pub len: u64,
    /// Anything else that decides how to decode it.
    pub attributes: Attributes,
}
/// A typed range of a segment.
#[derive(Clone, Debug, PartialEq)]
pub struct Tensor {
    /// Position in [`Model::segments`].
    pub segment: usize,
    /// Name, unique within the segment.
    pub name: String,
    /// Element type as the format names it.
    pub element: String,
    /// Extents.
    pub shape: Vec<u64>,
    /// First byte, counted from the start of the segment.
    pub offset: u64,
    /// Length in bytes.
    pub len: u64,
}
/// A declared computation.
#[derive(Clone, Debug, PartialEq)]
pub struct Steps {
    /// How numbers must be computed. Two contracts can disagree in the last
    /// bits on the same graph.
    pub contract: String,
    /// The operation whose result is wanted.
    pub output: u32,
    /// Operations in any order.
    pub operations: Vec<Operation>,
    /// Anything else that identifies the program.
    pub attributes: Attributes,
}
/// One declared operation.
#[derive(Clone, Debug, PartialEq)]
pub struct Operation {
    /// Its number in the source, which becomes its identity.
    pub id: u32,
    /// Kind and parameters in the format's own terms.
    pub attributes: Attributes,
    /// Operand numbers in order. Repeats are separate uses.
    pub operands: Vec<u32>,
    /// Tensors by the attribute that named them and their position in
    /// [`Model::tensors`].
    pub tensors: Vec<(String, usize)>,
}
/// Why a model cannot become a graph.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Defect {
    /// Two things with this name or number, or no valid number at all.
    Identity(String),
    /// Something refers to an operation, tensor or segment that is not there.
    Missing(String),
    /// A tensor lies outside its segment.
    Extent(String),
    /// Knotrail refused a declaration, for example a name with a space in it.
    Declaration(String, Error),
}
impl std::fmt::Display for Defect {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Identity(what) => write!(f, "{what} is not unique or not valid"),
            Self::Missing(what) => write!(f, "{what} does not exist"),
            Self::Extent(what) => write!(f, "tensor {what} lies outside its segment"),
            Self::Declaration(what, e) => write!(f, "{what} cannot be stored: {e:?}"),
        }
    }
}
impl std::error::Error for Defect {}

impl Model {
    /// Edits that declare the whole model in an empty graph. They depend on
    /// what the source says and not on the order in which it was read.
    pub fn edits(&self) -> Result<Vec<Edit>, Defect> {
        let mut graph = Declaring::default();
        for segment in &self.segments {
            graph.segment(segment)?;
        }
        for tensor in &self.tensors {
            graph.tensor(tensor, self.segment(tensor.segment)?)?;
        }
        if let Some(steps) = &self.program {
            self.program(&mut graph, steps)?;
        }
        self.source(&mut graph)?;
        Ok(graph.edits())
    }
    fn segment(&self, at: usize) -> Result<&Segment, Defect> {
        let segment = self.segments.get(at);
        segment.ok_or_else(|| Defect::Missing(format!("segment number {at}")))
    }
    fn tensor(&self, at: usize) -> Result<Id, Defect> {
        let tensor = self.tensors.get(at);
        let tensor = tensor.ok_or_else(|| Defect::Missing(format!("tensor number {at}")))?;
        Ok(tensor_id(&self.segment(tensor.segment)?.name, &tensor.name))
    }
    fn source(&self, graph: &mut Declaring) -> Result<(), Defect> {
        let format = [(property::FORMAT, Value::Text(&self.format))];
        graph.node(SOURCE, label::SOURCE, &format, &self.attributes)?;
        let mut declared: Vec<Id> = self.segments.iter().map(|s| segment_id(&s.name)).collect();
        declared.sort_unstable();
        declared.extend(self.program.iter().map(|_| PROGRAM));
        // Every target has one such use, so it can lend its identity.
        let uses = declared.iter().map(|id| (*id, *id));
        graph.row(SOURCE, role::DECLARES, uses)
    }
    fn program(&self, graph: &mut Declaring, steps: &Steps) -> Result<(), Defect> {
        let known: BTreeSet<u32> = steps.operations.iter().map(|o| o.id).collect();
        let find = |id: u32| match known.contains(&id) {
            true => Ok(Id::from(id)),
            false => Err(Defect::Missing(format!("operation {id}"))),
        };
        for operation in &steps.operations {
            let owner = operation.id;
            if owner > MAX_OPERATION {
                return Err(Defect::Identity(format!("operation {owner}")));
            }
            if operation.operands.len().max(operation.tensors.len()) > MAX_USES {
                return Err(Defect::Declaration(named(owner.into()), Error::Limit));
            }
            graph.node(owner.into(), label::OPERATION, &[], &operation.attributes)?;
            for (slot, operand) in (0..).zip(&operation.operands) {
                let id = operand_use(owner, slot);
                graph.edge(owner.into(), id, find(*operand)?, role::DEPENDS_ON, &[])?;
            }
            for (slot, (attribute, tensor)) in (0..).zip(&operation.tensors) {
                let id = tensor_use(owner, slot);
                let named = [(property::ATTRIBUTE, Value::Text(attribute))];
                let tensor = self.tensor(*tensor)?;
                graph.edge(owner.into(), id, tensor, role::USES, &named)?;
            }
        }
        let contract = [(property::CONTRACT, Value::Text(&steps.contract))];
        graph.node(PROGRAM, label::PROGRAM, &contract, &steps.attributes)?;
        let output = find(steps.output)?;
        // Its own identity is free, because only the source points at it.
        graph.edge(PROGRAM, SOURCE, output, role::OUTPUT, &[])
    }
}
fn named(id: Id) -> String {
    format!("occurrence {id}")
}
/// Declarations collected so far.
#[derive(Default)]
struct Declaring {
    nodes: BTreeMap<Id, Body>,
    rows: BTreeMap<Id, Vec<EdgeDecl>>,
    /// Identities of all uses, which a graph does not take twice.
    uses: BTreeSet<Id>,
}
impl Declaring {
    fn segment(&mut self, segment: &Segment) -> Result<(), Defect> {
        let fixed = [
            (property::NAME, Value::Text(&segment.name)),
            (property::PATH, Value::Text(&segment.path)),
            (
                property::BYTES,
                Value::Resource(segment.digest, segment.len),
            ),
        ];
        let id = segment_id(&segment.name);
        self.node(id, label::SEGMENT, &fixed, &segment.attributes)
    }
    fn tensor(&mut self, tensor: &Tensor, segment: &Segment) -> Result<(), Defect> {
        let end = tensor.offset.checked_add(tensor.len);
        if end.is_none_or(|end| end > segment.len) {
            return Err(Defect::Extent(tensor.name.clone()));
        }
        let shape = Attribute::uints(&tensor.shape);
        let fixed = [
            (property::NAME, Value::Text(&tensor.name)),
            (property::ELEMENT, Value::Text(&tensor.element)),
            (property::SHAPE, shape.value()),
            (property::OFFSET, Value::Uint(tensor.offset)),
            (property::LENGTH, Value::Uint(tensor.len)),
        ];
        let id = tensor_id(&segment.name, &tensor.name);
        self.node(id, label::TENSOR, &fixed, &Attributes::new())?;
        // A tensor has one use, so it can lend its identity.
        self.edge(id, id, segment_id(&segment.name), role::STORED_IN, &[])
    }
    fn node(
        &mut self,
        id: Id,
        label: &str,
        fixed: &[(&str, Value<'_>)],
        declared: &Attributes,
    ) -> Result<(), Defect> {
        let mut all = fixed.to_vec();
        all.extend(declared.iter().map(|(name, v)| (name.as_str(), v.value())));
        // A property that is declared twice is refused here as well.
        let body = Body::new(label, id, &all);
        let body = body.map_err(|e| Defect::Declaration(format!("{label} {id}"), e))?;
        match self.nodes.insert(id, body) {
            Some(_) => Err(Defect::Identity(format!("{label} {id}"))),
            None => Ok(()),
        }
    }
    fn edge(
        &mut self,
        owner: Id,
        id: Id,
        target: Id,
        role: &str,
        properties: &[(&str, Value<'_>)],
    ) -> Result<(), Defect> {
        let body = Body::new(role, owner, properties);
        let body = body.map_err(|e| Defect::Declaration(named(owner), e))?;
        if !self.uses.insert(id) {
            return Err(Defect::Identity(format!("use {id}")));
        }
        self.rows.entry(owner).or_default().push(EdgeDecl {
            id,
            target,
            port: 0,
            weight: 1.0,
            body,
        });
        Ok(())
    }
    fn row(
        &mut self,
        owner: Id,
        role: &str,
        uses: impl Iterator<Item = (Id, Id)>,
    ) -> Result<(), Defect> {
        for (id, target) in uses {
            self.edge(owner, id, target, role, &[])?;
        }
        Ok(())
    }
    fn edits(self) -> Vec<Edit> {
        let nodes = self
            .nodes
            .into_iter()
            .map(|(id, body)| Edit::PutNode(id, body));
        let rows = self.rows.into_iter();
        nodes
            .chain(rows.map(|(id, row)| Edit::SetRow(id, row)))
            .collect()
    }
}
