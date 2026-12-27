//! LARQL's own run of the whole checkpoint, which knows nothing of the graph.
use crate::{model::Backend, program::Straight};
use larql_vindex::format::vindex3::{
    encode::encode_system,
    inspect::inspect_container,
    opplan::{
        exec::{execute_plan, operands::OperandStore},
        plan_component_ops,
    },
};
use std::{
    error::Error,
    fs,
    path::{Path, PathBuf},
    process,
    time::{Duration, Instant},
};

const COMPONENT: &str = "target";

/// Removed when it goes.
pub struct Scratch(pub PathBuf);
impl Scratch {
    pub fn new(name: &str) -> Result<Self, Box<dyn Error>> {
        let name = format!("knotrail-{name}-{}", process::id());
        let path = std::env::temp_dir().join(name);
        fs::create_dir_all(&path)?;
        Ok(Self(path))
    }
}
impl Drop for Scratch {
    fn drop(&mut self) {
        // Best effort. It is in the system's temporary directory.
        let _ = fs::remove_dir_all(&self.0);
    }
}
type Ran = Result<(Straight, Duration), Box<dyn Error>>;
type Runs = Box<dyn Fn(&Backend, &[usize], usize) -> Ran>;
/// Convert the checkpoint as LARQL does, plan it and run it.
pub fn run(checkpoint: &Path, backend: &Backend, tokens: &[usize]) -> Ran {
    open(checkpoint)?(backend, tokens, 5)
}
/// The same for running several texts. The time is that of the fastest of some
/// runs, with loading the weights in each.
pub fn open(checkpoint: &Path) -> Result<Runs, Box<dyn Error>> {
    let container = Scratch::new("container")?;
    let inventory = larql_models::inventory::build_inventory(checkpoint)?;
    encode_system(&[(COMPONENT.into(), inventory)], &container.0)?;
    let inspection = inspect_container(&container.0, false)?;
    let outcome = plan_component_ops(&inspection, &container.0, COMPONENT)?;
    let plan = outcome.plan.ok_or("LARQL has no plan for this")?;
    let store = OperandStore::open(&container.0, &inspection)?;
    Ok(Box::new(
        move |backend: &Backend, tokens: &[usize], rounds: usize| {
            // The operands are read from there.
            let _ = &container;
            let tokens: Vec<u32> = tokens.iter().map(|token| *token as u32).collect();
            let mut fastest = Duration::MAX;
            let mut last = None;
            for _ in 0..rounds {
                let start = Instant::now();
                let trace = execute_plan(&plan, &store, &tokens, &**backend)?;
                fastest = fastest.min(start.elapsed());
                last = Some(trace);
            }
            let trace = last.ok_or("nothing ran")?;
            let mut out = Straight {
                scores: trace.logits.ok_or("no scores")?,
                ..Straight::default()
            };
            for position in 0..tokens.len() {
                for layer in &trace.layers {
                    out.attention_sums
                        .push(layer.post_attention.rows()[position].clone());
                    out.feed_sums
                        .push(layer.post_layer.rows()[position].clone());
                }
            }
            Ok((out, fastest))
        },
    ))
}
