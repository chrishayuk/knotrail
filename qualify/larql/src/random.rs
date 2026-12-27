//! A checkpoint with random weights that is small enough to need no download.
//! Its window is short, so that attention really is cut off.
use crate::weights;
use knotrail_qualify::{Dice, Outcome};
use safetensors::{serialize_to_file, tensor::TensorView, Dtype};
use std::{fs, path::Path};

const HIDDEN: usize = 8;
pub const LAYERS: usize = 3;
/// Enough for the tokens that the scenario puts in.
const VOCABULARY: usize = 1_600;
const SEED: u64 = 20_261_226;

/// Write one for texts of at most so many tokens.
pub fn checkpoint(directory: &Path, positions: usize) -> Outcome<()> {
    let config = serde_json::json!({
        "architectures": ["GPTNeoForCausalLM"],
        "model_type": "gpt_neo",
        "activation_function": "gelu_new",
        "attention_layers": ["global", "local", "global"],
        "attention_types": [[["global", "local", "global"], 1]],
        "hidden_size": HIDDEN,
        "intermediate_size": null,
        "num_heads": 2,
        "num_layers": LAYERS,
        "vocab_size": VOCABULARY,
        "max_position_embeddings": positions,
        "window_size": 3,
        "layer_norm_epsilon": 1e-5,
        "torch_dtype": "float32",
    });
    fs::write(directory.join(weights::CONFIG), config.to_string())?;
    let mut sizes = vec![
        ("wte.weight".to_string(), vec![VOCABULARY, HIDDEN]),
        ("wpe.weight".to_string(), vec![positions, HIDDEN]),
        ("ln_f.weight".to_string(), vec![HIDDEN]),
        ("ln_f.bias".to_string(), vec![HIDDEN]),
    ];
    for layer in 0..LAYERS {
        let inner = 4 * HIDDEN;
        let of_layer: [(&str, &[usize]); 13] = [
            ("ln_1.weight", &[HIDDEN]),
            ("ln_1.bias", &[HIDDEN]),
            ("ln_2.weight", &[HIDDEN]),
            ("ln_2.bias", &[HIDDEN]),
            ("attn.attention.q_proj.weight", &[HIDDEN, HIDDEN]),
            ("attn.attention.k_proj.weight", &[HIDDEN, HIDDEN]),
            ("attn.attention.v_proj.weight", &[HIDDEN, HIDDEN]),
            ("attn.attention.out_proj.weight", &[HIDDEN, HIDDEN]),
            ("attn.attention.out_proj.bias", &[HIDDEN]),
            ("mlp.c_fc.weight", &[inner, HIDDEN]),
            ("mlp.c_fc.bias", &[inner]),
            ("mlp.c_proj.weight", &[HIDDEN, inner]),
            ("mlp.c_proj.bias", &[HIDDEN]),
        ];
        let named = of_layer.map(|(name, size)| (format!("h.{layer}.{name}"), size.to_vec()));
        sizes.extend(named);
    }
    let mut dice = Dice(SEED);
    let mut data = vec![];
    for (name, size) in sizes {
        let count = size.iter().product();
        let numbers = (0..count).map(|_| dice.below(2_000) as f32 / 1_000.0 - 1.0);
        let bytes: Vec<u8> = numbers.flat_map(f32::to_le_bytes).collect();
        data.push((format!("transformer.{name}"), size, bytes));
    }
    let views = data.iter().map(|(name, size, bytes)| {
        let view = TensorView::new(Dtype::F32, size.clone(), bytes)?;
        Ok((name.clone(), view))
    });
    let views = views.collect::<Outcome<Vec<_>>>()?;
    serialize_to_file(views, None, &directory.join(weights::TENSORS))?;
    Ok(())
}
