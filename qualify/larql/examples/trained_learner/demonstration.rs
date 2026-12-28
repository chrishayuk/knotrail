//! All steps in order, each in processes of its own.
use super::{
    compare::ensure,
    courses::{HEARD, MAIN, MISHEARD_AT, NOTES, OTHER, RIGHT, SILENCED_AT, WRONG},
};
use knotrail_qualify::Outcome;
use std::{
    env, fs,
    path::Path,
    process::{Command, Output},
};

/// Ticks before anything else happens.
const LONG: u64 = 100;
/// Ticks in the save of a process that gets killed.
const PER_SAVE: u64 = 4;
/// Values of a save at which processes die, one after the other. A save encodes
/// the observation of each tick first and then the results, so the first is among
/// the ticks and the later ones are among the results. That is checked by counting.
const DEATHS: [u64; 3] = [2, PER_SAVE + 1, 40];

struct Processes<'d> {
    checkpoint: &'d Path,
    directory: &'d Path,
}
impl Processes<'_> {
    fn output(&self, rest: &[&str]) -> Outcome<Output> {
        let mut own = Command::new(env::current_exe()?);
        Ok(own
            .arg(self.checkpoint)
            .arg(self.directory)
            .args(rest)
            .output()?)
    }
    /// Run a command to its end. Returns what it printed.
    fn run(&self, rest: &[&str]) -> Outcome<String> {
        let output = self.output(rest)?;
        if !output.status.success() {
            let reason = String::from_utf8_lossy(&output.stderr);
            return Err(format!("{rest:?} failed: {reason}").into());
        }
        Ok(String::from_utf8(output.stdout)?)
    }
    /// Learn in a process that kills itself inside its save.
    fn die(&self, value: u64) -> Outcome<String> {
        let output = self.output(&["die", &PER_SAVE.to_string(), &value.to_string()])?;
        // Only a signal leaves no code.
        if output.status.code().is_some() {
            let reason = String::from_utf8_lossy(&output.stderr);
            return Err(format!("it did not die at value {value}: {reason}").into());
        }
        Ok(String::from_utf8(output.stdout)?)
    }
    fn learn(&self, course: &str, ticks: u64, per_save: u64) -> Outcome<String> {
        self.run(&["learn", course, &ticks.to_string(), &per_save.to_string()])
    }
}
/// The numbers of each line that starts with this word, without names.
fn lines(printed: &str, word: &str) -> Vec<Vec<f64>> {
    let lines = printed
        .lines()
        .filter_map(|line| line.strip_prefix(word)?.strip_prefix(' '));
    let numbers = |line: &str| {
        line.split(' ')
            .filter_map(|word| word.parse().ok())
            .collect()
    };
    lines.map(numbers).collect()
}
fn line<const N: usize>(printed: &str, word: &str) -> Outcome<[f64; N]> {
    let found = lines(printed, word).into_iter().next().unwrap_or_default();
    let count = found.len();
    found
        .try_into()
        .map_err(|_| format!("{count} numbers for {word}").into())
}
/// Median and largest of one number of each line.
fn spread(lines: &[Vec<f64>], at: usize) -> (f64, f64) {
    let mut numbers: Vec<f64> = lines.iter().map(|line| line[at]).collect();
    numbers.sort_by(f64::total_cmp);
    match numbers.last() {
        Some(most) => (numbers[numbers.len() / 2], *most),
        None => (f64::NAN, f64::NAN),
    }
}
fn show(what: &str, lines: &[Vec<f64>], at: usize) {
    let (median, most) = spread(lines, at);
    println!("   {what}: median {median}, most {most}");
}
fn measures(printed: &str) {
    let (steps, saves) = (lines(printed, "step"), lines(printed, "save"));
    let names = [
        "tick, ms",
        "operations examined in a tick",
        "operations run in a tick",
    ];
    for (at, name) in names.into_iter().enumerate() {
        show(name, &steps, at);
    }
    let names = [
        "save, ms",
        "results in a save",
        "bytes of evidence and results",
        "bytes of graph",
    ];
    for (at, name) in names.into_iter().enumerate() {
        show(name, &saves, at);
    }
}
/// Every save wrote one tick, at most one graph and exactly the results that ran
/// since the last one.
fn writes_only_what_is_new(printed: &str, ticks: u64) -> Outcome<()> {
    let (steps, saves) = (lines(printed, "step"), lines(printed, "saved"));
    ensure(
        saves.len() as u64 == ticks && steps.len() == saves.len(),
        "a save is missing",
    )?;
    for (step, saved) in steps.iter().zip(saves) {
        let [_, ticks, rows, results, graphs, encoded] = saved[..] else {
            return Err("a save says too little".into());
        };
        ensure(
            ticks == 1.0 && graphs <= 1.0,
            "a save wrote old ticks or graphs",
        )?;
        ensure(
            results == step[2],
            "a save wrote other results than those that ran",
        )?;
        ensure(
            encoded == ticks + rows,
            "a save looked at more than the places that are new",
        )?;
    }
    Ok(())
}
/// Processes that die inside a save. A complete one follows each, and must find
/// exactly what was saved. Returns the ticks there are then.
fn die_and_go_on(all: &Processes<'_>, mut ticks: u64) -> Outcome<u64> {
    for value in DEATHS {
        let printed = all.die(value)?;
        let [found] = line(&printed, "opened")?;
        ensure(found == ticks as f64, "it opened something else")?;
        ensure(printed.contains("saving "), "it died before its save")?;
        ensure(!printed.contains("saved "), "it finished its save")?;
        let [found] = line(&all.learn(MAIN, 1, 1)?, "opened")?;
        ensure(found == ticks as f64, "it did not find what was saved")?;
        ticks += 1;
    }
    Ok(ticks)
}
fn size(directory: &Path) -> Outcome<u64> {
    let mut bytes = 0;
    for entry in fs::read_dir(directory)? {
        let found = entry?.metadata()?;
        bytes += if found.is_file() { found.len() } else { 0 };
    }
    Ok(bytes)
}
pub fn run(checkpoint: &Path, directory: &Path) -> Outcome<()> {
    let all = Processes {
        checkpoint,
        directory,
    };
    let [first] = line(&all.run(&["create"])?, "first_bytes")?;
    all.learn(MAIN, 1, 1)?;
    all.run(&["plain", MAIN])?;
    println!("1 run: the scores of the first tick are those of LARQL's own run, bit for bit");

    let learned = all.learn(MAIN, LONG - 1, 1)?;
    let [_, compared] = line(&learned, "agrees")?;
    println!(
        "2 learn: {LONG} ticks, and {compared} results and all graphs are those of the reference"
    );
    writes_only_what_is_new(&learned, LONG - 1)?;
    println!("3 save: each tick wrote only itself, its graph and the results that ran in it");
    measures(&learned);

    let ticks = die_and_go_on(&all, LONG)?;
    let killed = DEATHS.len();
    println!("4 stop: {killed} processes killed themselves inside a save, and each next one found what was saved and ran nothing of it again");
    let grouped = all.learn(MAIN, 5 * PER_SAVE, PER_SAVE)?;
    for saved in lines(&grouped, "saved") {
        let [_, ticks, rows, _, _, encoded] = saved[..] else {
            return Err("a save says too little".into());
        };
        let is_known = ticks == PER_SAVE as f64 && encoded == ticks + rows && encoded > 40.0;
        ensure(is_known, "the processes did not die where they should have")?;
    }
    let ticks = ticks + 5 * PER_SAVE;

    let read = all.run(&["history", MAIN])?;
    let [found, compared, graphs] = line(&read, "history")?;
    ensure(found == ticks as f64, "ticks are missing")?;
    println!("5 read back: {compared} results and {graphs} graphs of {ticks} ticks, and one earlier tick alone");
    let misheard = all.run(&["mishear"])?;
    let [compared, ran, derived, took] = line(&misheard, "corrected")?;
    println!("  correct: {ran} operations ran and {derived} graphs were derived in {took} ms, then {compared} results were those of the reference that was right from the start");
    let is_branch = lines(&misheard, "branched") == [vec![MISHEARD_AT as f64]];
    ensure(
        is_branch,
        "the wrong course does not leave the right one where it was wrong",
    )?;
    let corrected = all.run(&["correct"])?;
    let is_shared = lines(&corrected, "branched") == [vec![HEARD as f64]];
    ensure(is_shared, "the corrected course needed graphs of its own")?;
    let [compared, ran, derived, took] = line(&corrected, "corrected")?;
    println!("  correct in another process: {ran} operations ran, since the first course had saved the same results. {derived} graphs were derived in {took} ms, and {compared} results and the names of all graphs were those of the first course");
    for (course, ticks) in [(RIGHT, HEARD as u64), (WRONG, HEARD as u64)] {
        let read = all.run(&["history", course])?;
        ensure(
            line::<3>(&read, "history")?[0] == ticks as f64,
            "a course is not whole",
        )?;
    }

    let silenced = all.run(&["silence"])?;
    let [compared, effects, differ, worse] = line(&silenced, "silenced")?;
    all.learn(OTHER, 3, 1)?;
    let start = lines(&silenced, "branched");
    let is_there = start.len() == 1 && (SILENCED_AT as f64..ticks as f64).contains(&start[0][0]);
    ensure(
        is_there,
        "the branch does not start where the change was made",
    )?;
    println!("6 branch: one part silenced at tick {SILENCED_AT} changed {effects} results and {differ} losses, by {worse} in all. {compared} results compared, taken back, kept on a branch from tick {} and learned on there", start[0][0]);

    for case in all.run(&["cases"])?.lines() {
        println!("7 {case}");
    }
    let rest = NOTES.len() as u64 - ticks;
    let last = all.learn(MAIN, rest, 1)?;
    ensure(
        line(&last, "opened")? == [ticks as f64],
        "another course moved the first",
    )?;
    writes_only_what_is_new(&last, rest)?;
    let mut compared = 0.0;
    for course in [MAIN, WRONG, RIGHT, OTHER] {
        compared += line::<3>(&all.run(&["history", course])?, "history")?[1];
    }
    println!(
        "8 all: {compared} results of four courses and their graphs are those of the reference"
    );
    println!("   the last {rest} of {} ticks:", NOTES.len());
    measures(&last);

    let plain = all.run(&["plain", MAIN])?;
    let [rows, prefixes, larql, loops, own] = line(&plain, "plain")?;
    println!("   {rows} rows and the scores at {prefixes} lengths equal LARQL's own run of the checkpoint");
    let ([open], [recall]) = (line(&plain, "open_ms")?, line(&plain, "recall_ms")?);
    println!(
        "   open after {} ticks: {open} ms, and {recall} ms to read all results",
        NOTES.len()
    );
    println!("   the whole text again: {larql} ms by LARQL with loading, {loops} ms by a loop");
    println!("   the reference, which keeps keys and values and learns: {own} ms a tick");
    println!(
        "   first graph {first} bytes, all files {} bytes",
        size(directory)?
    );
    print!("{}", lines_of(&all.run(&["losses"])?, "loss "));
    Ok(())
}
fn lines_of(printed: &str, start: &str) -> String {
    let lines = printed.lines().filter(|line| line.starts_with(start));
    lines.map(|line| format!("   {line}\n")).collect()
}
