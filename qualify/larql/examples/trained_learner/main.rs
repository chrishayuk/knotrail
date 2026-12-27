//! A pretrained model that learns while it reads, with all that it learns kept by
//! Knotrail.
//!
//! cargo run --release --locked --manifest-path qualify/larql/Cargo.toml \
//!     --example trained_learner -- CHECKPOINT NEW_DIRECTORY
//!
//! The weights that were trained stay in the checkpoint. What is learned is how
//! much each part of the model counts for the prediction, and later how much to
//! trust what followed the last time the same token came. Both are weights on
//! uses in the graph, and every new token changes them for the next tick.
//!
//! This runs all steps, each in processes of its own, and checks them against
//! a learner of plain loops. With `random` for CHECKPOINT it makes a small
//! model of random weights first. Those say nothing about how well it learns.
#[path = "../../../src/bin/learner/death.rs"]
mod death;
#[allow(dead_code)]
#[path = "../../src/model.rs"]
mod model;
#[allow(dead_code)]
#[path = "../../src/program.rs"]
mod program;
#[path = "../../src/random.rs"]
mod random;
#[allow(dead_code)]
#[path = "../../src/weights.rs"]
mod weights;
#[allow(dead_code)]
#[path = "../../src/whole.rs"]
mod whole;

mod cases;
mod commands;
mod compare;
mod courses;
mod demonstration;
mod gradient;
mod keeper;
mod plan;
mod reference;
mod rules;
mod witness;

use knotrail_qualify::Outcome;
use model::Model;
use plan::Plan;
use rules::Rules;
use std::{env, fs, path::Path, process::ExitCode, sync::Arc};

const RANDOM: &str = "random";
const USAGE: &str = "usage: trained_learner CHECKPOINT|random NEW_DIRECTORY
       trained_learner CHECKPOINT DIRECTORY create|mishear|correct|silence|cases|losses
       trained_learner CHECKPOINT DIRECTORY learn COURSE TICKS TICKS_PER_SAVE
       trained_learner CHECKPOINT DIRECTORY die TICKS value|graph NUMBER
       trained_learner CHECKPOINT DIRECTORY history|plain COURSE";

fn rules(checkpoint: &Path) -> Outcome<Rules> {
    let (weights, bytes) = weights::read(checkpoint)?;
    let backend = model::backend("production").ok_or("no backend")?;
    let model = Model::new(weights, &bytes, backend);
    let plan = Plan {
        layers: model.shape().is_local.len(),
        back: courses::NOTES.len() - 1,
    };
    Ok(Rules {
        model: Arc::new(model),
        plan,
    })
}
fn run() -> Outcome<()> {
    let args: Vec<String> = env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let [checkpoint, directory, ref command @ ..] = args[..] else {
        return Err(USAGE.into());
    };
    let (checkpoint, directory) = (Path::new(checkpoint), Path::new(directory));
    if command.is_empty() {
        fs::create_dir(directory)?;
        let made = directory.join(RANDOM);
        if checkpoint != Path::new(RANDOM) {
            return demonstration::run(checkpoint, directory);
        }
        fs::create_dir(&made)?;
        random::checkpoint(&made, 256)?;
        return demonstration::run(&made, directory);
    }
    let rules = rules(checkpoint)?;
    match command[..] {
        ["create"] => commands::create(rules, directory),
        ["learn", course, ticks, per_save] => {
            commands::learn(rules, directory, course, ticks.parse()?, per_save.parse()?)
        }
        ["die", ticks, point, number] => {
            death::choose(point, number.parse()?)?;
            commands::learn(rules, directory, courses::MAIN, ticks.parse()?, u64::MAX)?;
            Err("the process should have died".into())
        }
        ["history", course] => commands::history(rules, directory, course),
        ["plain", course] => commands::plain(rules, checkpoint, directory, course),
        ["mishear"] => commands::mishear(rules, directory),
        ["correct"] => commands::correct(rules, directory),
        ["silence"] => commands::silence(rules, directory),
        ["cases"] => cases::run(&rules),
        ["losses"] => commands::losses(rules, directory),
        _ => Err(USAGE.into()),
    }
}
fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(reason) => {
            eprintln!("{reason}");
            ExitCode::FAILURE
        }
    }
}
