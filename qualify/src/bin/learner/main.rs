//! A learner that keeps everything in Knotrail and goes on in another process.
//!
//! It predicts a number from named sensors. Each error moves the weights, and
//! where errors stay large it adds an input. It has no files of its own.
//!
//! cargo run --release -p knotrail-qualify --bin learner -- measure NEW_DIR 1000000 20
//!
//! That creates a graph and learns in several processes. `demonstrate` checks
//! the ten steps that goal 6 asks for, one by one, with processes that die in the
//! middle of a save. `kills` kills many at random moments. The commands are also there for themselves, for example:
//!
//! learner create DIR 1000000
//! learner learn DIR main 200 1
//! learner history DIR main
//!
//! Every tick and graph is printed. `compare` reads that and computes the same
//! with ordinary vectors.
//!
//! With `all`, `learn` first asks for every result there is. Without, nothing
//! that the learner does not need is computed. With 0 ticks per save it saves
//! nothing. Measurements go to standard error.
mod death;
mod demonstration;
mod feed;
mod graph;
mod keeper;
mod operations;
mod processes;
mod reference;

use keeper::{print_all, print_graph, print_step, revision, Keeper, Save, GRAPH, RESULTS};
use knotrail::{
    ordered2::{diff, Graph},
    Id,
};
use knotrail_qualify::{Meter, Outcome};
use operations::{Value, MODEL, TRUTH};
use std::{env, fs, io, path::Path, process, time::Instant};

#[global_allocator]
static METER: Meter = Meter;

const MAIN: &str = "main";
const USAGE: &str = "usage: learner create DIR SIZE
       learner learn DIR COURSE TICKS TICKS_PER_SAVE [all]
       learner history DIR COURSE
       learner what-if DIR TICK truth|SENSOR VALUE NEW_COURSE
       learner fork DIR truth|SENSOR VALUE NEW_COURSE
       learner compare < PRINTED
       learner die DIR TICKS value|graph NUMBER
       learner kills NEW_DIR SIZE COUNT
       learner demonstrate NEW_DIR SIZE
       learner measure NEW_DIR SIZE TICKS [all]";

fn percentiles(what: &str, mut values: Vec<f64>) {
    values.sort_by(f64::total_cmp);
    let Some(last) = values.len().checked_sub(1) else {
        return;
    };
    let at = |q: f64| values[(last as f64 * q) as usize];
    let (median, late, most) = (at(0.5), at(0.99), at(1.0));
    eprintln!("{what} p50={median:.3} p99={late:.3} max={most:.3}");
}
fn create(directory: &Path, size: u64) -> Outcome<()> {
    let start = Instant::now();
    let first = graph::first(size)?;
    keeper::create(directory, MAIN, &first)?;
    eprintln!("create_ms={:.0}", start.elapsed().as_secs_f64() * 1e3);
    Ok(())
}
fn learn(directory: &Path, course: &str, ticks: u64, per_save: u64, all: bool) -> Outcome<()> {
    let mut keeper = Keeper::open(directory, course)?;
    let before = keeper.ticks();
    print_graph(course, &keeper.store, keeper.session().revision(), before)?;
    let (mut steps, mut saves, mut doubted) = (vec![], vec![], vec![]);
    for tick in before..before + ticks {
        // There has to be a tick to ask about.
        if all && tick == before.max(1) {
            let start = Instant::now();
            let ran = keeper.ask_for_all()?;
            let millis = start.elapsed().as_secs_f64() * 1e3;
            eprintln!("ask_for_all_ms={millis:.0} ran={ran}");
        }
        let start = Instant::now();
        keeper.step()?;
        steps.push(start.elapsed().as_secs_f64() * 1e3);
        doubted.push(keeper.session().spent().invalidated as f64);
        print_step(course, keeper.session(), tick)?;
        let tip = keeper.session().revision();
        print_graph(course, &keeper.store, tip, tick + 1)?;
        let is_due = (tick + 1 - before).is_multiple_of(per_save) || tick + 1 == before + ticks;
        if is_due && per_save > 0 {
            saves.push(keeper.save()?);
            if saves.len() == 1 {
                print_logs(directory);
            }
        }
    }
    if let Some(first) = steps.first() {
        eprintln!("first_step_ms={first:.3}");
    }
    percentiles("step_ms", steps.split_off(1.min(steps.len())));
    percentiles("step_doubted", doubted);
    if let Some(first) = saves.first() {
        eprintln!("first_save_ms={:.3}", first.millis);
    }
    let each = |figure: fn(&Save) -> f64| saves.iter().map(figure).collect();
    percentiles("save_ms", each(|save| save.millis));
    percentiles("save_results_bytes", each(|save| save.results as f64));
    percentiles("save_commits_bytes", each(|save| save.commits as f64));
    Ok(())
}
/// Everything that ever was, read back by a process that computed none of it.
fn history(directory: &Path, course: &str) -> Outcome<()> {
    let mut keeper = Keeper::open(directory, course)?;
    keeper.recall()?;
    let session = keeper.session();
    print_all(course, session, &keeper.store)?;
    let published = keeper.published()?;
    for (ticks, found) in (0..).zip(&published) {
        print_graph(course, &keeper.store, *found, ticks)?;
    }
    let learned = (0..=session.ticks()).map(|ticks| revision(session, ticks));
    if !learned.eq(published) {
        return Err("the branch is not what was learned".into());
    }
    Ok(())
}
fn change(keeper: &Keeper, tick: u64, what: &str, value: f64) -> Outcome<(Id, Value)> {
    let node = keeper.place(what)?;
    if node == TRUTH {
        return Ok((node, Value::Number(value)));
    }
    let Some(Value::Term { weight, read, .. }) = keeper.session().value(tick, node) else {
        return Err(format!("{what} is no input at tick {tick}").into());
    };
    let (weight, read, product) = (*weight, *read, value);
    let replaced = Value::Term {
        weight,
        read,
        product,
    };
    Ok((node, replaced))
}
/// Change the past, compare, and take it back. The other course is kept on a
/// branch of its own.
fn what_if(directory: &Path, tick: u64, what: &str, value: f64, name: &str) -> Outcome<()> {
    let mut keeper = Keeper::open(directory, MAIN)?;
    keeper.recall()?;
    let node = keeper.place(what)?;
    keeper.evolution.demand(&keeper.store, tick, [node])?;
    let (node, replaced) = change(&keeper, tick, what, value)?;
    let tip = keeper.session().revision();
    let probed = format!("{name}-tried");
    for course in [name, &probed] {
        println!("change {course} {tick} {what} {:016x}", value.to_bits());
    }

    let store = &mut keeper.store;
    let tried = keeper.evolution.probe(|probe| -> Outcome<_> {
        probe.intervene(store, tick, node, Some(replaced.clone()))?;
        print_all(&probed, probe.session(), store)?;
        Ok(probe.session().revision())
    })?;
    print_all(MAIN, keeper.session(), &keeper.store)?;
    if keeper.session().revision() != tip {
        return Err("trying it left something behind".into());
    }

    let session = keeper.session();
    let predicted = |session: &keeper::Learned| -> Vec<Option<Value>> {
        let ticks = 0..session.ticks();
        ticks.map(|t| session.value(t, MODEL).cloned()).collect()
    };
    let before = predicted(session);
    let store = &mut keeper.store;
    keeper
        .evolution
        .intervene(store, tick, node, Some(replaced))?;
    print_all(name, keeper.session(), &keeper.store)?;
    let other = keeper.session().revision();
    if other != tried {
        return Err("trying it gave another graph".into());
    }
    let after = predicted(keeper.session());
    let differ = before.iter().zip(&after).filter(|(a, b)| a != b).count();
    let graphs = [tip, other].map(|revision| Graph::open(&keeper.store, revision));
    let [before, after] = graphs;
    let uses = diff(&before?, &after?)?.edges.len();
    println!("compared {name} predictions {differ} uses {uses}");
    keeper.save_as(name)?;

    let store = &mut keeper.store;
    keeper.evolution.intervene(store, tick, node, None)?;
    print_all(MAIN, keeper.session(), &keeper.store)?;
    if keeper.session().revision() != tip {
        return Err("taking it back gave another graph".into());
    }
    // Opening it publishes its graphs, on a branch from where it went apart.
    drop(keeper);
    Keeper::open(directory, name)?;
    Ok(())
}
/// A branch from the last graph, on which the next tick goes differently.
fn fork(directory: &Path, what: &str, value: f64, name: &str) -> Outcome<()> {
    let mut keeper = Keeper::open(directory, MAIN)?;
    keeper.recall()?;
    keeper.save_as(name)?;
    drop(keeper);
    let mut keeper = Keeper::open(directory, name)?;
    let tick = keeper.ticks();
    keeper.recall()?;
    keeper.step()?;
    let (node, replaced) = change(&keeper, tick, what, value)?;
    println!("change {name} {tick} {what} {:016x}", value.to_bits());
    keeper.correct_last(node, replaced)?;
    print_all(name, keeper.session(), &keeper.store)?;
    keeper.save()?;
    Ok(())
}
/// All that SQLite wrote, whole pages with their journal, since the files were
/// opened. That is only so if they were closed before.
fn print_logs(directory: &Path) {
    let [graphs, results] = [GRAPH, RESULTS].map(|name| {
        let log = directory.join(format!("{name}-wal"));
        fs::metadata(log).map_or(0, |log| log.len())
    });
    eprintln!("first_save_log graphs={graphs} results={results}");
}
fn print_sizes(directory: &Path) -> Outcome<()> {
    let (mut first, mut later, mut results) = (0, 0, 0);
    for entry in fs::read_dir(directory)? {
        let (name, bytes) = {
            let entry = entry?;
            (entry.file_name(), entry.metadata()?.len())
        };
        match name.to_string_lossy() {
            name if name.ends_with(".pack") => first += bytes,
            name if name.starts_with(GRAPH) => later += bytes,
            _ => results += bytes,
        }
    }
    eprintln!("disk first_graph={first} later_graphs={later} results={results}");
    Ok(())
}
fn run() -> Outcome<()> {
    let args: Vec<String> = env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let started = Instant::now();
    match args[..] {
        ["create", dir, size] => create(Path::new(dir), size.parse()?),
        ["learn", dir, course, ticks, per_save, ref all @ ..] if matches!(all, [] | ["all"]) => {
            let (ticks, per_save) = (ticks.parse()?, per_save.parse()?);
            learn(Path::new(dir), course, ticks, per_save, !all.is_empty())
        }
        ["history", dir, course] => history(Path::new(dir), course),
        ["what-if", dir, tick, what, value, name] => {
            what_if(Path::new(dir), tick.parse()?, what, value.parse()?, name)
        }
        ["fork", dir, what, value, name] => fork(Path::new(dir), what, value.parse()?, name),
        ["compare"] => {
            for line in reference::compare(&io::read_to_string(io::stdin())?)? {
                println!("{line}");
            }
            return Ok(());
        }
        ["die", dir, ticks, point, number] => {
            death::choose(point, number.parse()?)?;
            learn(Path::new(dir), MAIN, ticks.parse()?, u64::MAX, false)?;
            Err("the process should have died".into())
        }
        ["kills", dir, size, count] => {
            return demonstration::random_kills(Path::new(dir), size, count.parse()?);
        }
        ["demonstrate", dir, size] => {
            return demonstration::run(Path::new(dir), size.parse()?);
        }
        ["measure", dir, size, ticks, ref all @ ..] if matches!(all, [] | ["all"]) => {
            return processes::measure(Path::new(dir), size, ticks, !all.is_empty())
        }
        _ => return Err(USAGE.into()),
    }?;
    eprintln!("whole_ms={:.0}", started.elapsed().as_secs_f64() * 1e3);
    print_sizes(Path::new(args[1]))
}
fn main() {
    let (outcome, peak) = Meter::peak(run);
    eprintln!("peak_mb={}", peak >> 20);
    if let Err(reason) = outcome {
        eprintln!("{reason}");
        process::exit(1);
    }
}
