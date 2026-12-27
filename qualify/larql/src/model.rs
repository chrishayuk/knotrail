//! Each operation of the model, carried out by LARQL. Nothing here computes.
use crate::weights::{Norm, Shape, Weights};
use knotrail::snapshot::{pin, Pin};
use larql_models::{
    config::{Activation, NormType, ParameterFreeQkNorm, PositionPolicy},
    ExpertGatePolicy,
};
use larql_vindex::format::vindex3::{
    graph::policy::AttentionSpan,
    opplan::exec::{
        backend::{
            AttentionCall, AttentionStepCall, BiasCall, FfnCall, NormCall, PlanBackend,
            ProjectCall, WeightSlice,
        },
        kv::HistoryRange,
        kv_view::{KvRows, KvView},
        production::ProductionBackend,
        reference::ReferenceBackend,
    },
};

/// The revision in the manifest, so that a new one makes everything run again.
const LARQL: &str = "927d6969524f7bcfad373ce66fe81fd5a05c918e";
pub type Answer = Result<Vec<f32>, String>;
pub type Backend = Box<dyn PlanBackend + Send + Sync>;

/// LARQL's own two ways to carry out an operation.
pub fn backend(name: &str) -> Option<Backend> {
    match name {
        "production" => Some(Box::new(ProductionBackend::new())),
        "reference" => Some(Box::new(ReferenceBackend::new())),
        _ => None,
    }
}
pub struct Model {
    weights: Weights,
    backend: Backend,
    version: Pin,
}
/// Rows lent by the graph, the first at a position.
struct Rows<'a> {
    base: usize,
    rows: &'a [&'a [f32]],
}
impl KvRows for Rows<'_> {
    fn row(&self, position: usize) -> &[f32] {
        self.rows[position - self.base]
    }
}
fn said(e: impl std::fmt::Display) -> String {
    e.to_string()
}
impl Model {
    pub fn new(weights: Weights, bytes: &[u8], backend: Backend) -> Self {
        let named = format!("{LARQL} {}", backend.identity());
        let version = pin(&[&pin(bytes)[..], named.as_bytes()].concat());
        Self {
            weights,
            backend,
            version,
        }
    }
    pub fn version(&self) -> Pin {
        self.version
    }
    pub fn shape(&self) -> &Shape {
        &self.weights.shape
    }
    /// A row for each token, one after the other. Only a learner needs this.
    #[allow(dead_code)]
    pub fn table(&self) -> &[f32] {
        &self.weights.tokens
    }
    /// What the last norm multiplies with. Only a learner needs this.
    #[allow(dead_code)]
    pub fn last_gain(&self) -> &[f32] {
        &self.weights.last_norm.gain
    }
    pub fn token(&self, token: usize) -> Answer {
        let shape = self.shape();
        if token >= shape.vocabulary {
            return Err(format!("no token {token}"));
        }
        let table = &self.weights.tokens;
        Ok(self.backend.embed(table, shape.hidden, token as u32, None))
    }
    pub fn place(&self, position: usize) -> Answer {
        let shape = self.shape();
        if position >= shape.positions {
            return Err(format!("no position {position}"));
        }
        let table = &self.weights.places;
        Ok(self
            .backend
            .embed(table, shape.hidden, position as u32, None))
    }
    /// The first row plus every other, in the order given.
    pub fn add(&self, rows: &[&[f32]]) -> Answer {
        let (first, others) = rows.split_first().ok_or("nothing to add")?;
        let mut sum = first.to_vec();
        for row in others {
            if row.len() != sum.len() {
                return Err("rows of different widths".into());
            }
            self.backend.residual_add(&mut sum, row);
        }
        Ok(sum)
    }
    pub fn scale(&self, row: &[f32], by: f32) -> Vec<f32> {
        let mut scaled = row.to_vec();
        self.backend.scale_row(&mut scaled, by);
        scaled
    }
    /// The first row minus the second.
    pub fn subtract(&self, rows: [&[f32]; 2]) -> Answer {
        self.add(&[rows[0], &self.scale(rows[1], -1.0)])
    }
    fn normed(&self, norm: &Norm, x: &[f32]) -> Vec<f32> {
        self.backend.norm(NormCall {
            kind: NormType::LayerNorm,
            x,
            weight: &norm.gain,
            bias: &norm.bias,
            weight_offset: 0.0,
            eps: self.shape().epsilon,
        })
    }
    /// The two of a layer, and the one behind all layers.
    pub fn norm(&self, at: usize, x: &[f32]) -> Answer {
        let layers = self.weights.layers.iter().flat_map(|layer| &layer.norms);
        let mut norms = layers.chain([&self.weights.last_norm]);
        let norm = norms.nth(at).ok_or(format!("no norm {at}"))?;
        self.is_wide(x)?;
        Ok(self.normed(norm, x))
    }
    fn is_wide(&self, x: &[f32]) -> Result<(), String> {
        let is_wide = x.len() == self.shape().hidden;
        is_wide.then_some(()).ok_or("a row of another width".into())
    }
    fn layer(&self, layer: usize) -> Result<&crate::weights::Layer, String> {
        let found = self.weights.layers.get(layer);
        found.ok_or(format!("no layer {layer}"))
    }
    fn project(&self, weight: &[f32], x: &[f32]) -> Answer {
        self.is_wide(x)?;
        let hidden = self.shape().hidden;
        let call = ProjectCall {
            weight: WeightSlice::F32(weight),
            out_dim: hidden,
            in_dim: hidden,
            x,
        };
        self.backend.project(call).map_err(said)
    }
    pub fn key(&self, layer: usize, x: &[f32]) -> Answer {
        self.project(&self.layer(layer)?.key, x)
    }
    pub fn value(&self, layer: usize, x: &[f32]) -> Answer {
        self.project(&self.layer(layer)?.value, x)
    }
    fn sight(&self, layer: usize) -> (AttentionSpan, Option<usize>) {
        match self.shape().is_local[layer] {
            true => (AttentionSpan::Sliding, Some(self.shape().window)),
            false => (AttentionSpan::Full, None),
        }
    }
    /// The first earlier position that a position can see, as LARQL says.
    pub fn sees_from(&self, layer: usize, position: usize) -> usize {
        let (span, window) = self.sight(layer);
        HistoryRange::of_span(span, window)
            .required_range(position)
            .start
    }
    /// One position, with the keys and values of earlier ones from `base` on.
    pub fn attention(
        &self,
        layer: usize,
        [base, position]: [usize; 2],
        x: Vec<f32>,
        keys: &[&[f32]],
        values: &[&[f32]],
    ) -> Answer {
        self.is_wide(&x)?;
        let weights = self.layer(layer)?;
        let (span, window) = self.sight(layer);
        let Shape { hidden, heads, .. } = *self.shape();
        if keys.len() != values.len() || base + keys.len() != position {
            return Err("other sources than this position has".into());
        }
        let [keys, values] = [keys, values].map(|rows| Rows { base, rows });
        let rows = KvView::new(base, position, &keys, &values).map_err(said)?;
        let op = AttentionCall {
            inputs: &[x],
            hidden,
            num_q_heads: heads,
            num_kv_heads: heads,
            head_dim: hidden / heads,
            w_q: WeightSlice::F32(&weights.query),
            w_k: WeightSlice::F32(&weights.key),
            w_v: WeightSlice::F32(&weights.value),
            w_o: WeightSlice::F32(&weights.out),
            qk_norm: None,
            parameter_free_qk_norm: ParameterFreeQkNorm {
                q: false,
                k: false,
                v: false,
            },
            qk_norm_eps: self.shape().epsilon,
            query_scale: None,
            score_scale: 1.0,
            logit_softcapping: None,
            position: PositionPolicy::None,
            span,
            window,
            gate: None,
            bias: Some(BiasCall {
                q: None,
                k: None,
                v: None,
                o: Some(&weights.out_bias),
            }),
            sinks: None,
            rope_angles: Default::default(),
        };
        let step = AttentionStepCall::new(op, position, rows).map_err(said)?;
        Ok(self.backend.attention_step(step).map_err(said)?.output)
    }
    pub fn feed(&self, layer: usize, x: &[f32]) -> Answer {
        self.is_wide(x)?;
        let weights = self.layer(layer)?;
        let call = FfnCall {
            x,
            hidden: self.shape().hidden,
            intermediate: self.shape().inner,
            gate: None,
            up: WeightSlice::F32(&weights.up),
            down: WeightSlice::F32(&weights.down),
            activation: Activation::GeluTanh,
            gate_policy: ExpertGatePolicy::Gated,
            up_bias: Some(&weights.up_bias),
            down_bias: Some(&weights.down_bias),
        };
        self.backend.ffn(call).map_err(said)
    }
    /// A score for every token, from the same table that tokens are read from.
    pub fn scores(&self, x: &[f32]) -> Answer {
        self.is_wide(x)?;
        let table = WeightSlice::F32(&self.weights.tokens);
        let Shape {
            hidden, vocabulary, ..
        } = *self.shape();
        let scores = self
            .backend
            .output_head(table, vocabulary, hidden, x, None, None);
        scores.map_err(said)
    }
}
