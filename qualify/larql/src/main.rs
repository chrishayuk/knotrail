//! Does Knotrail follow changes to a real pretrained model exactly, and how much
//! does it look at and run? See docs/compute.md for what it found.
//!
//! cargo run --release --manifest-path qualify/larql/Cargo.toml -- CHECKPOINT
mod model;
mod program;
#[cfg(test)]
mod random;
mod scenario;
#[cfg(test)]
mod tests;
mod weights;
mod whole;

use knotrail::compute::Dependence;
use knotrail_qualify::{
    repeat, Cost, Dice, Expect, Meter, Outcome, Qualification, Report, Step, Subject, Who,
};
use model::{backend, Model};
use program::{options, straight, Plan, Program, Rows, Straight};
use std::{
    env,
    path::{Path, PathBuf},
    process::{Command, ExitCode},
    sync::Arc,
    time::{Duration, Instant},
};

#[global_allocator]
static METER: Meter = Meter;

const CHECKPOINT: &str = "KNOTRAIL_CHECKPOINT";
const USAGE: &str = "usage: knotrail-qualify-larql [CHECKPOINT] [--positions N] [--probes N] \
                     [--backend production|reference] [--rounds N] [--resume DIRECTORY]";
/// `Once upon a time there was a little girl named Lily. She loved to`, over and
/// over.
const PROMPT: [usize; 15] = [
    7454, 2402, 257, 640, 612, 373, 257, 1310, 2576, 3706, 20037, 13, 1375, 6151, 284,
];
const SEED: u64 = 20_261_226;

struct Arguments {
    checkpoint: Option<PathBuf>,
    positions: usize,
    probes: usize,
    rounds: usize,
    backend: String,
    resume: Option<PathBuf>,
}
fn arguments() -> Outcome<Arguments> {
    let mut out = Arguments {
        checkpoint: env::var_os(CHECKPOINT).map(PathBuf::from),
        positions: 16,
        probes: 240,
        rounds: 5,
        backend: "production".into(),
        resume: None,
    };
    let mut args = env::args().skip(1);
    while let Some(arg) = args.next() {
        let mut next = || args.next().ok_or(USAGE);
        match arg.as_str() {
            "--positions" => out.positions = next()?.parse()?,
            "--probes" => out.probes = next()?.parse()?,
            "--rounds" => out.rounds = next()?.parse()?,
            "--backend" => out.backend = next()?,
            "--resume" => out.resume = Some(next()?.into()),
            path if !path.starts_with('-') => out.checkpoint = Some(path.into()),
            _ => return Err(USAGE.into()),
        }
    }
    Ok(out)
}
fn load(when: &str) {
    let said = Command::new("uptime").output();
    let said = said.map(|out| String::from_utf8_lossy(&out.stdout).trim().to_string());
    println!("load {when}: {}", said.unwrap_or("unknown".into()));
}
fn run() -> Outcome<bool> {
    let arguments = arguments()?;
    let Some(checkpoint) = arguments
        .checkpoint
        .as_deref()
        .filter(|p| weights::is_present(p))
    else {
        println!(
            "SKIPPED: no model was qualified. Name a directory with {} and {}, as an argument \
             or in {CHECKPOINT}.",
            weights::CONFIG,
            weights::TENSORS
        );
        return Ok(true);
    };
    let (weights, bytes) = weights::read(checkpoint)?;
    let backend = backend(&arguments.backend).ok_or(USAGE)?;
    let model = Arc::new(Model::new(weights, &bytes, backend));
    drop(bytes);
    let plan = Plan {
        layers: model.shape().is_local.len(),
        positions: arguments.positions,
    };
    if plan.positions < 8 {
        return Err("fewer than 8 positions leave no room for the changes".into());
    }
    let tokens: Vec<usize> = PROMPT.into_iter().cycle().take(plan.positions).collect();
    let make = || Program {
        model: model.clone(),
        dependence: Dependence::Value,
    };
    let subject = || -> Outcome<Subject<'_, Program, Rows>> {
        Ok(Subject {
            operations: &make,
            codec: &|| Rows,
            graph: plan.declare(&model, &tokens)?,
            observed: vec![],
            options: options(),
        })
    };
    if let Some(directory) = &arguments.resume {
        return resume(subject()?, &plan, directory);
    }
    load("before");
    let shape = model.shape();
    println!(
        "{} layers, {} wide, {} positions, {} backend of LARQL",
        plan.layers, shape.hidden, plan.positions, arguments.backend
    );

    // First: is the graph the model?
    let mut all = Qualification::new(subject()?)?;
    let alone = straight(&model, &tokens)?;
    let own = model::backend(&arguments.backend).ok_or(USAGE)?;
    let (larql, whole) = whole::run(checkpoint, &own, &tokens)?;
    let [loops, wholes] = [&alone, &larql].map(|other| agree(&all, &plan, other));
    println!("rows and scores equal to a loop over the same operations: {loops:?}");
    println!("rows and scores equal to LARQL's run of the checkpoint: {wholes:?}");
    println!("most likely next: {}", likely(&alone.scores));
    let mut is_right = [loops, wholes].iter().all(|(same, all)| same == all);

    scenario::exchange_all(&mut all, &plan)?;
    scenario::hide_and_show(&mut all, &plan, &tokens)?;
    scenario::change_values(&mut all, &plan, &tokens)?;
    scenario::refuse(&mut all, &plan)?;
    scenario::audit(&mut all, &plan)?;
    scenario::intervene(&mut all, &plan, &mut Dice(SEED), arguments.probes)?;
    let left = whole::Scratch::new("left")?;
    all.leave(&left.0)?;
    let steps = all.steps().to_vec();
    let report = all.finish()?;
    is_right &= show(&report);

    let child = Command::new(env::current_exe()?)
        .arg(checkpoint)
        .args(["--positions", &plan.positions.to_string()])
        .args(["--backend", &arguments.backend])
        .arg("--resume")
        .arg(&left.0)
        .status()?;
    is_right &= child.success();

    println!(
        "\nEach alone, the fastest of {} for each step:",
        arguments.rounds
    );
    alone_again(&subject()?, &steps, arguments.rounds)?;
    let strict = || Program {
        model: model.clone(),
        dependence: Dependence::History,
    };
    let strict = Subject {
        operations: &strict,
        ..subject()?
    };
    let exchanges = scenario::additions(&plan).len();
    let all = repeat(&strict, &steps[..exchanges], Who::Full)?.steps;
    let sum = |of: fn(&Cost) -> u64| all.iter().map(of).sum::<u64>();
    let (examined, ran) = (sum(|c| c.examined), sum(|c| c.ran));
    println!("\nThe first {exchanges} exchanges, if every use depended on history: {examined} examined, {ran} ran");
    let mut fastest = Duration::MAX;
    let mut peak = 0;
    for _ in 0..20 {
        let start = Instant::now();
        let (out, most) = Meter::peak(|| straight(&model, &tokens));
        fastest = fastest.min(start.elapsed());
        peak = most;
        out?;
    }
    println!(
        "a loop without any graph: {fastest:?}, peak {} KB",
        peak / 1000
    );
    println!("LARQL's own run, loading its weights each time: {whole:?}");
    load("after");
    Ok(is_right)
}
/// The five highest log-probabilities.
fn likely(scores: &[f32]) -> String {
    let most = scores.iter().copied().fold(f32::MIN, f32::max);
    let total: f64 = scores.iter().map(|s| f64::from(s - most).exp()).sum();
    let mut ranked: Vec<_> = scores.iter().enumerate().collect();
    ranked.sort_unstable_by(|a, b| b.1.total_cmp(a.1));
    let shown = ranked[..5].iter().map(|(token, score)| {
        let log = f64::from(**score - most) - total.ln();
        format!("{token} {log:.6}")
    });
    shown.collect::<Vec<_>>().join(", ")
}
/// How many rows are equal bit for bit, and how many were compared.
fn agree(all: &scenario::Model<'_>, plan: &Plan, other: &Straight) -> (usize, usize) {
    let bits = |row: &[f32]| row.iter().map(|n| n.to_bits()).collect::<Vec<_>>();
    let places = (0..plan.positions).flat_map(|p| (0..plan.layers).map(move |l| (l, p)));
    let of = |part| places.clone().map(move |(l, p)| plan.part(l, p, part));
    let sums = of(program::Part::AttentionSum).zip(&other.attention_sums);
    let fed = of(program::Part::FeedSum).zip(&other.feed_sums);
    let rows: Vec<_> = sums
        .chain(fed)
        .chain([(plan.scores(), &other.scores)])
        .collect();
    let is_same = |id, row: &[f32]| all.value(id).map(|own| bits(own)) == Some(bits(row));
    let same = rows.iter().filter(|(id, row)| is_same(*id, row)).count();
    (same, 2 * plan.positions * plan.layers + 1)
}
fn show(report: &Report) -> bool {
    println!("\n{report}");
    for finding in report.findings.iter().take(20) {
        println!("  {finding}");
    }
    report.is_clean()
}
/// Go on in this process from what another one left.
fn resume(subject: Subject<'_, Program, Rows>, plan: &Plan, directory: &Path) -> Outcome<bool> {
    let (mut all, restart) = Qualification::take_up(subject, directory)?;
    println!("\nIn a new process: {restart:?}");
    for (_, id) in scenario::additions(plan).into_iter().step_by(17) {
        let edit = knotrail_qualify::exchanged(&all.graph()?, id, [0, 1])?;
        let change = knotrail_qualify::Change::Edit(vec![edit]);
        let step = Step::new("exchange, resumed", "exchange", change);
        all.step(step.expecting(Expect::Same { ran: 1 }))?;
    }
    scenario::intervene(&mut all, plan, &mut Dice(SEED + 1), 24)?;
    // Nothing changed in between, so nothing had to run.
    let is_exact = restart.wrong == 0 && restart.ran == 0;
    if !is_exact {
        println!("the restart ran operations again or gave other results");
    }
    Ok(show(&all.finish()?) && is_exact)
}
fn alone_again(
    subject: &Subject<'_, Program, Rows>,
    steps: &[Step<Vec<f32>>],
    rounds: usize,
) -> Outcome<()> {
    let steps: Vec<_> = steps
        .iter()
        .filter(|step| !is_audit(step))
        .cloned()
        .collect();
    let counted: Vec<_> = steps
        .iter()
        .filter(|s| s.expect != Expect::Refused)
        .collect();
    println!(
        "| Who | Changes | First run µs | Held KB | Peak KB | Examined | Ran | All changes ms |"
    );
    println!("|---|---:|---:|---:|---:|---:|---:|---:|");
    let mut groups: Vec<&str> = vec![];
    for step in &counted {
        if !groups.contains(&step.group) {
            groups.push(step.group);
        }
    }
    let mut by_group = vec![];
    for who in [Who::Full, Who::Early, Who::Plain] {
        let mut best = repeat(subject, &steps, who)?;
        for _ in 1..rounds {
            let again = repeat(subject, &steps, who)?;
            best.first.time = best.first.time.min(again.first.time);
            for (best, again) in best.steps.iter_mut().zip(again.steps) {
                best.time = best.time.min(again.time);
            }
        }
        let sum = |of: fn(&Cost) -> u64| best.steps.iter().map(of).sum::<u64>();
        println!(
            "| {who:?} | {} | {} | {} | {} | {} | {} | {:.1} |",
            best.steps.len(),
            best.first.time.as_micros(),
            best.held / 1000,
            best.peak / 1000,
            sum(|c| c.examined),
            sum(|c| c.ran),
            best.steps.iter().map(|c| c.time.as_secs_f64()).sum::<f64>() * 1e3
        );
        by_group.push(best.steps);
    }
    println!("\n| Change | Steps | µs, all | Early | Plain | Peak KB, all | Early | Plain |");
    println!("|---|---:|---:|---:|---:|---:|---:|---:|");
    for group in groups {
        let of = |costs: &[Cost]| -> (f64, usize) {
            let costs = costs
                .iter()
                .zip(&counted)
                .filter(|(_, step)| step.group == group);
            let costs: Vec<&Cost> = costs.map(|(cost, _)| cost).collect();
            let mut times: Vec<_> = costs.iter().map(|c| c.time).collect();
            times.sort_unstable();
            let peak = costs.iter().map(|c| c.peak).max().unwrap_or(0);
            (times[times.len() / 2].as_secs_f64() * 1e6, peak)
        };
        let [full, early, plain] = [0, 1, 2].map(|who| of(&by_group[who]));
        let count = counted.iter().filter(|step| step.group == group).count();
        println!(
            "| {group} | {count} | {:.0} | {:.0} | {:.0} | {:.1} | {:.1} | {:.1} |",
            full.0,
            early.0,
            plain.0,
            full.1 as f64 / 1e3,
            early.1 as f64 / 1e3,
            plain.1 as f64 / 1e3
        );
    }
    Ok(())
}
fn is_audit(step: &Step<Vec<f32>>) -> bool {
    step.group == scenario::AUDITED || step.group.ends_with("an audit")
}
fn main() -> ExitCode {
    match run() {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => {
            println!("FAILED: see the findings above");
            ExitCode::FAILURE
        }
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}
