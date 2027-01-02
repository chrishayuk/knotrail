//! Random histories of a graph that learns, run by contenders that must agree.
//!
//! Some occurrences are editors: what they compute proposes edits, so ticks
//! run on different commits. After every step a plain evaluator that applies
//! those edits to its own graph, an evolution built from nothing, a live one,
//! one that goes through probes and refused calls, three that are saved and
//! resumed with room for no, few and all results, and one that is resumed on demand
//! are compared: results, what is pending, causes, provenance, the commit of
//! every tick and every node and row of the learned graphs.
//!
//! `KNOTRAIL_EVOLUTIONS_SEEDS` sets how many seeds run,
//! `KNOTRAIL_EVOLUTIONS_FIRST` the first of them and
//! `KNOTRAIL_EVOLUTIONS_STEPS` the length of each history.
#[path = "evolutions/crew.rs"]
mod crew;
#[path = "histories/dice.rs"]
mod dice;
#[path = "evolutions/learn.rs"]
mod learn;
#[path = "evolutions/learner.rs"]
mod learner;
#[path = "evolutions/lessons.rs"]
mod lessons;
#[path = "histories/model.rs"]
mod model;
#[path = "histories/ops.rs"]
mod ops;
#[allow(dead_code)]
#[path = "histories/plain.rs"]
mod plain;
#[path = "evolutions/run.rs"]
mod run;
#[path = "evolutions/script.rs"]
mod script;
#[path = "../../tests/saved/shelf.rs"]
mod shelf;
#[path = "evolutions/sight.rs"]
mod sight;

use run::{run, Failure, Stats};
use script::{script, Script, Step};
use std::{env, time::Instant};

const SEEDS: &str = "KNOTRAIL_EVOLUTIONS_SEEDS";
const FIRST: &str = "KNOTRAIL_EVOLUTIONS_FIRST";
const STEPS: &str = "KNOTRAIL_EVOLUTIONS_STEPS";
const DEFAULT_SEEDS: u64 = 40;
const DEFAULT_FIRST: u64 = 1;
const DEFAULT_STEPS: u64 = 30;
/// How many shorter histories are tried to make a failing one small.
const SHRINKS: usize = 300;

fn setting(name: &str, default: u64) -> u64 {
    let set = env::var(name).ok().and_then(|text| text.parse().ok());
    set.unwrap_or(default)
}
fn listed(steps: &[Step]) -> String {
    let lines = steps.iter().enumerate();
    lines
        .map(|(at, step)| format!("\n  {at}: {step}"))
        .collect()
}
fn taught(script: &Script) -> String {
    let mut text = String::new();
    for (editor, by_value) in &script.lessons {
        for (value, batch) in by_value.iter().enumerate() {
            let batch: Vec<String> = batch.iter().map(|lesson| lesson.to_string()).collect();
            text += &format!("\n  editor {editor}, value {value}: {}", batch.join("; "));
        }
    }
    text
}
/// A shorter history that still fails, with how it fails.
fn shrink(seed: u64, script: &Script, failure: Failure) -> (Vec<Step>, Failure) {
    let mut steps = script.steps[..=failure.step.min(script.steps.len() - 1)].to_vec();
    let mut failure = failure;
    let mut tries = 0;
    let mut at = 0;
    while at < steps.len() && tries < SHRINKS {
        let mut fewer = steps.clone();
        fewer.remove(at);
        tries += 1;
        match run(seed, script, &fewer) {
            Err(found) => {
                fewer.truncate(found.step + 1);
                (steps, failure) = (fewer, found);
            }
            Ok(_) => at += 1,
        }
    }
    (steps, failure)
}
/// Run the histories of some seeds, and fail with everything needed to look
/// into the first that differs.
fn agree(first: u64, seeds: u64, steps: u64) -> Stats {
    let mut total = Stats::default();
    for seed in first..first + seeds {
        let script = script(seed, steps);
        let failure = match run(seed, &script, &script.steps) {
            Ok(stats) => {
                total.add(&stats);
                continue;
            }
            Err(failure) => failure,
        };
        let (at, why) = (failure.step, failure.message.clone());
        let (shrunk, small) = shrink(seed, &script, failure);
        let bases: Vec<String> = script
            .bases
            .iter()
            .map(|base| format!("\n    {base}"))
            .collect();
        panic!(
            "seed {seed}: the contenders differ at step {at} of {steps}: {}\n\n{why}\n\n\
             replay with {FIRST}={seed} {SEEDS}=1 {STEPS}={steps}\n\n\
             first commits:{}\n\nlessons:{}\n\n\
             a shorter history that fails at its step {}:{}\n\nwhere it says: {}",
            script
                .steps
                .get(at)
                .map_or("the end".into(), Step::to_string),
            bases.concat(),
            taught(&script),
            small.step,
            listed(&shrunk),
            small.message,
        );
    }
    total
}
#[test]
fn random_evolutions_agree() {
    let first = setting(FIRST, DEFAULT_FIRST);
    let (seeds, steps) = (setting(SEEDS, DEFAULT_SEEDS), setting(STEPS, DEFAULT_STEPS));
    let started = Instant::now();
    let total = agree(first, seeds, steps);
    println!(
        "{seeds} seeds from {first}, {steps} steps each, in {:.1?}: {total:#?}",
        started.elapsed()
    );
    if (seeds, steps) == (DEFAULT_SEEDS, DEFAULT_STEPS) {
        let must = [
            total.accepted,
            total.refused,
            total.learned,
            total.occurrences_removed,
            total.occurrences_back,
            total.uses_removed,
            total.uses_back,
            total.graphs_again,
            total.rebased,
            total.restarts,
            total.asked,
            total.hidden,
            total.pending,
            total.trials.probes,
            total.trials.refused,
            total.trials.stopped,
        ];
        assert!(
            must.iter().all(|count| *count > 0),
            "the histories lack something: {total:#?}"
        );
    }
}
