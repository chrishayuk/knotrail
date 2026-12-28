//! Random histories of one graph, run by contenders that must agree.
//!
//! After every step a plain evaluator, a session built from nothing, a strict
//! incremental session, one that stops where values stay the same, one that
//! is saved and resumed, and one that goes through attempts that are taken
//! back are compared at every tick and occurrence. The plain evaluator knows
//! the graph only as this test made it, and shares no code with the engine.
//!
//! `KNOTRAIL_HISTORIES_SEEDS` sets how many seeds run, `KNOTRAIL_HISTORIES_FIRST`
//! the first of them and `KNOTRAIL_HISTORIES_STEPS` the length of each history.
#[path = "histories/contender.rs"]
mod contender;
#[path = "histories/dice.rs"]
mod dice;
#[path = "histories/model.rs"]
mod model;
#[path = "histories/ops.rs"]
mod ops;
#[path = "histories/plain.rs"]
mod plain;
#[path = "histories/runner.rs"]
mod runner;
#[path = "../../tests/saved/shelf.rs"]
mod shelf;
#[path = "histories/steps.rs"]
mod steps;
#[path = "histories/unasked.rs"]
mod unasked;
#[path = "histories/view.rs"]
mod view;

use runner::{run, shrink, Stats};
use std::{env, time::Instant};
use steps::{history, Step};

const SEEDS: &str = "KNOTRAIL_HISTORIES_SEEDS";
const FIRST: &str = "KNOTRAIL_HISTORIES_FIRST";
const STEPS: &str = "KNOTRAIL_HISTORIES_STEPS";
const DEFAULT_SEEDS: u64 = 60;
const DEFAULT_FIRST: u64 = 1;
const DEFAULT_STEPS: u64 = 40;
/// How many shorter histories are tried to make a failing one small.
const SHRINKS: usize = 400;

fn setting(name: &str, default: u64) -> u64 {
    let set = env::var(name).ok().and_then(|text| text.parse().ok());
    set.unwrap_or(default)
}
fn listed(steps: &[Step]) -> String {
    let lines = steps
        .iter()
        .enumerate()
        .map(|(at, step)| format!("\n  {at}: {step}"));
    lines.collect()
}
/// Run the histories of some seeds, and fail with everything needed to look
/// into the first that differs.
fn agree(first: u64, seeds: u64, steps: u64) -> Stats {
    let mut total = Stats::default();
    for seed in first..first + seeds {
        let (model, history) = history(seed, steps);
        let failure = match run(seed, &model, &history) {
            Ok(stats) => {
                total.add(&stats);
                continue;
            }
            Err(failure) => failure,
        };
        let (small, last) = shrink(seed, &model, &history, failure.clone(), SHRINKS);
        panic!(
            "seed {seed}: contenders differ after step {} of {steps}\nstep {}: {}\n{}\n\n\
             replay with: {FIRST}={seed} {SEEDS}=1 {STEPS}={steps} \
             cargo test --release -p knotrail-qualify --test histories random\n\n\
             the first graph:{model}\n\nshrunk to {} steps, which fail at step {} with:\n{}\n\
             the shrunk history:{}",
            failure.step,
            failure.step,
            history[failure.step],
            failure.message,
            small.len(),
            last.step,
            last.message,
            listed(&small),
        );
    }
    total
}
#[test]
fn random_histories_agree() {
    let seeds = setting(SEEDS, DEFAULT_SEEDS);
    let steps = setting(STEPS, DEFAULT_STEPS);
    let start = Instant::now();
    let total = agree(setting(FIRST, DEFAULT_FIRST), seeds, steps);
    println!(
        "{seeds} seeds of {steps} steps in {:.1?}: {total:#?}",
        start.elapsed()
    );
    if seeds >= DEFAULT_SEEDS && steps >= DEFAULT_STEPS {
        assert_covers(&total);
    }
}
/// The histories are only worth something if they contain what they claim.
fn assert_covers(total: &Stats) {
    let trials = total.trials;
    let happened = [
        total.pending,
        total.unkept,
        total.cycles,
        total.silent,
        total.later,
        total.equals,
        trials.probes,
        trials.refused,
        trials.stopped,
        trials.lazy,
        trials.released,
        trials.restarts,
    ];
    assert!(happened.iter().all(|count| *count > 0), "{total:#?}");
    assert!(!total.shape.lacks_something(), "{total:#?}");
    assert!(!total.unasked.lacks_something(), "{total:#?}");
}
