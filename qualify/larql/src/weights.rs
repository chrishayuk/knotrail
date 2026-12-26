//! The tensors of a GPT-Neo checkpoint, as they are stored.
use safetensors::{Dtype, SafeTensors};
use serde_json::Value;
use std::{error::Error, fs, path::Path};

pub const CONFIG: &str = "config.json";
pub const TENSORS: &str = "model.safetensors";

/// What the configuration says. Anything else than GPT-Neo is refused.
#[derive(Clone, Debug, PartialEq)]
pub struct Shape {
    pub hidden: usize,
    pub inner: usize,
    pub heads: usize,
    pub vocabulary: usize,
    pub positions: usize,
    pub window: usize,
    pub epsilon: f64,
    /// For each layer, whether it sees only the window.
    pub is_local: Vec<bool>,
}
pub struct Layer {
    /// Before attention and before the feed-forward part.
    pub norms: [Norm; 2],
    pub query: Vec<f32>,
    pub key: Vec<f32>,
    pub value: Vec<f32>,
    pub out: Vec<f32>,
    pub out_bias: Vec<f32>,
    pub up: Vec<f32>,
    pub up_bias: Vec<f32>,
    pub down: Vec<f32>,
    pub down_bias: Vec<f32>,
}
pub struct Norm {
    pub gain: Vec<f32>,
    pub bias: Vec<f32>,
}
pub struct Weights {
    pub shape: Shape,
    pub tokens: Vec<f32>,
    pub places: Vec<f32>,
    pub layers: Vec<Layer>,
    pub last_norm: Norm,
}
fn shape(config: &Value) -> Result<Shape, Box<dyn Error>> {
    let number = |name: &str| {
        let found = config[name].as_u64().ok_or(format!("no {name}"))?;
        Ok::<_, String>(found as usize)
    };
    let known = ["gpt_neo", "gelu_new"];
    let named = [&config["model_type"], &config["activation_function"]];
    if named != known {
        return Err(format!("this is made for {known:?}, not {named:?}").into());
    }
    let layers = config["attention_layers"].as_array().ok_or("no layers")?;
    let is_local = layers.iter().map(|kind| match kind.as_str() {
        Some("local") => Ok(true),
        Some("global") => Ok(false),
        _ => Err(format!("unknown attention {kind}")),
    });
    let is_local = is_local.collect::<Result<Vec<_>, _>>()?;
    if is_local.len() != number("num_layers")? {
        return Err("the layers contradict each other".into());
    }
    // LARQL keeps this in 32 bits, and the last bits of a norm depend on it.
    let epsilon = config["layer_norm_epsilon"].as_f64().ok_or("no epsilon")?;
    let hidden = number("hidden_size")?;
    Ok(Shape {
        hidden,
        inner: number("intermediate_size").unwrap_or(4 * hidden),
        heads: number("num_heads")?,
        vocabulary: number("vocab_size")?,
        positions: number("max_position_embeddings")?,
        window: number("window_size")?,
        epsilon: f64::from(epsilon as f32),
        is_local,
    })
}
/// Whether a directory has the two files. The hub keeps them apart for some
/// models, and links to both in one directory will do.
pub fn is_present(directory: &Path) -> bool {
    [CONFIG, TENSORS]
        .iter()
        .all(|name| directory.join(name).is_file())
}
/// The weights, and the bytes that name them.
pub fn read(directory: &Path) -> Result<(Weights, Vec<u8>), Box<dyn Error>> {
    let shape = shape(&serde_json::from_slice(&fs::read(directory.join(CONFIG))?)?)?;
    let bytes = fs::read(directory.join(TENSORS))?;
    let tensors = SafeTensors::deserialize(&bytes)?;
    let load = |name: String, sizes: &[usize]| -> Result<Vec<f32>, Box<dyn Error>> {
        let tensor = tensors.tensor(&format!("transformer.{name}"))?;
        if tensor.dtype() != Dtype::F32 || tensor.shape() != sizes {
            return Err(format!("{name} is not {sizes:?} of 32 bits").into());
        }
        let (numbers, _) = tensor.data().as_chunks::<4>();
        let numbers = numbers.iter().map(|b| f32::from_le_bytes(*b));
        Ok(numbers.collect())
    };
    let (hidden, inner) = (shape.hidden, shape.inner);
    let norm = |name: String| -> Result<Norm, Box<dyn Error>> {
        Ok(Norm {
            gain: load(format!("{name}.weight"), &[hidden])?,
            bias: load(format!("{name}.bias"), &[hidden])?,
        })
    };
    let layer = |n: usize| -> Result<Layer, Box<dyn Error>> {
        let square = |name| load(format!("h.{n}.attn.attention.{name}"), &[hidden, hidden]);
        let bias = |name, size| load(format!("h.{n}.{name}"), &[size]);
        Ok(Layer {
            norms: [norm(format!("h.{n}.ln_1"))?, norm(format!("h.{n}.ln_2"))?],
            query: square("q_proj.weight")?,
            key: square("k_proj.weight")?,
            value: square("v_proj.weight")?,
            out: square("out_proj.weight")?,
            out_bias: bias("attn.attention.out_proj.bias", hidden)?,
            up: load(format!("h.{n}.mlp.c_fc.weight"), &[inner, hidden])?,
            up_bias: bias("mlp.c_fc.bias", inner)?,
            down: load(format!("h.{n}.mlp.c_proj.weight"), &[hidden, inner])?,
            down_bias: bias("mlp.c_proj.bias", hidden)?,
        })
    };
    let layers = (0..shape.is_local.len()).map(layer);
    let weights = Weights {
        tokens: load("wte.weight".into(), &[shape.vocabulary, hidden])?,
        places: load("wpe.weight".into(), &[shape.positions, hidden])?,
        layers: layers.collect::<Result<_, _>>()?,
        last_norm: norm("ln_f".into())?,
        shape,
    };
    Ok((weights, bytes))
}
