//! The ten steps that goal 6 asks for, each checked for itself.
use super::{processes, reference, MAIN};
use knotrail_qualify::Outcome;
use std::{
    collections::BTreeSet,
    fs,
    hash::{BuildHasher, RandomState},
    path::Path,
    process::Stdio,
    time::{Duration, Instant},
};

/// Ticks between two saves of a process that gets killed. Each has a graph of
/// its own to publish, so a save takes a while.
const PER_SAVE: u64 = 6;
/// Processes that die one after the other, each at the value or the graph of its
/// save with this number, and how many graphs are then left to publish. The
/// second of a pair dies while it publishes what the first one left.
///
/// A save encodes the values of its ticks first and those of its results from
/// the 55th on. If results were written in a transaction of their own, only a
/// death among them would show it.
const DEATHS: [(&[(&str, u64)], u64); 6] = [
    (&[("value", 1)], 0),
    (&[("value", 40)], 0),
    (&[("value", 60)], 0),
    (&[("graph", 1)], PER_SAVE - 1),
    (&[("graph", 1), ("graph", 2)], PER_SAVE - 3),
    (&[("graph", PER_SAVE - 1)], 1),
];
/// The learner has at most eight inputs, so it touches no more than this.
const MOST_RESULTS: u64 = 24;
const MOST_GRAPH_BYTES: u64 = 1 << 16;
/// Ticks after which an input for the tide has been added.
const LONG: u64 = 80;

fn ensure(holds: bool, otherwise: &str) -> Outcome<()> {
    match holds {
        true => Ok(()),
        false => Err(otherwise.into()),
    }
}
struct Demonstration<'d> {
    directory: &'d Path,
    printed: String,
    /// Ticks of each course so far.
    ticks: u64,
}
impl Demonstration<'_> {
    fn run(&mut self, command: &str, rest: &[&str]) -> Outcome<String> {
        let text = processes::run(self.directory, command, rest, Stdio::piped())?;
        self.printed += &text;
        Ok(text)
    }
    /// Everything printed so far is what the reference gets.
    fn agrees(&self) -> Outcome<Vec<String>> {
        Ok(reference::compare(&self.printed)?)
    }
}
/// What a process found when it opened a course.
fn opened(printed: &str) -> Outcome<(u64, u64)> {
    let mut lines = printed.lines();
    let line = lines.find_map(|line| line.strip_prefix("opened "));
    let words: Vec<&str> = line.unwrap_or_default().split(' ').collect();
    match words[..] {
        [_, ticks, "unpublished", graphs] => Ok((ticks.parse()?, graphs.parse()?)),
        _ => Err("nothing was opened".into()),
    }
}
/// What the processes so far must have saved, and what they may have.
#[derive(Default)]
struct Saved {
    complete: u64,
    possible: u64,
    killed: u64,
    /// Killed processes that had not opened the course yet.
    unopened: u64,
    /// Processes that did not find the last save, because it was cut off.
    lost: u64,
    /// Processes that found some graphs of a save published and some not.
    between_graphs: u64,
}
impl Saved {
    fn at(ticks: u64) -> Self {
        Self {
            complete: ticks,
            possible: ticks,
            ..Self::default()
        }
    }
    fn follow(&mut self, printed: &str) -> Outcome<()> {
        for line in printed.lines() {
            match line.split(' ').collect::<Vec<_>>()[..] {
                ["opened", _, found, "unpublished", graphs] => {
                    let (found, graphs) = (found.parse()?, graphs.parse::<u64>()?);
                    // A save can have finished just before the end.
                    let is_saved = [self.complete, self.possible].contains(&found);
                    ensure(is_saved, "it is not the last complete save")?;
                    let is_one_save = graphs <= PER_SAVE;
                    ensure(is_one_save, "more graphs are missing than one save")?;
                    self.lost += u64::from(found < self.possible);
                    self.between_graphs += u64::from((1..PER_SAVE).contains(&graphs));
                    (self.complete, self.possible) = (found, found);
                }
                ["saving", ticks] => self.possible = ticks.parse()?,
                ["evidence", ticks] | ["saved", ticks, ..] => {
                    self.complete = ticks.parse()?;
                    self.possible = self.complete;
                }
                _ => {}
            }
        }
        Ok(())
    }
    fn follow_killed(&mut self, printed: &str) -> Outcome<()> {
        self.killed += 1;
        self.unopened += u64::from(!printed.contains("opened "));
        self.follow(printed)
    }
}
/// One figure of every save.
fn figures(printed: &str, name: &str) -> Vec<u64> {
    let saves = printed.lines().filter(|line| line.starts_with("saved "));
    let figure = |line: &str| {
        let mut words = line.split(' ').filter_map(|word| word.split_once('='));
        words.find(|(found, _)| *found == name)?.1.parse().ok()
    };
    saves.filter_map(figure).collect()
}
/// The inputs of a course after so many ticks, without their weights.
fn inputs(printed: &str, ticks: u64) -> Option<Vec<&str>> {
    let start = format!("graph {MAIN} {ticks} ");
    let line = printed.lines().find_map(|line| line.strip_prefix(&start))?;
    let names = line.split(',').filter_map(|input| input.split_once(':'));
    Some(names.map(|(name, _)| name).collect())
}
fn learn_long(directory: &Path) -> Outcome<String> {
    let rest = [MAIN, &LONG.to_string(), "1"];
    processes::run(directory, "learn", &rest, Stdio::piped())
}
/// Every save wrote one tick and what the learner touched in it.
fn persists_only_changes(small: &str, large: &str) -> Outcome<String> {
    let mut most = 0;
    for printed in [small, large] {
        let saves = figures(printed, "ticks").len() as u64;
        ensure(saves == LONG, "a save is missing")?;
        let is_one = |name| figures(printed, name).iter().all(|n| *n == 1);
        ensure(
            is_one("ticks") && is_one("graphs"),
            "a save wrote old ticks",
        )?;
        let results = figures(printed, "results").into_iter().max();
        ensure(results <= Some(MOST_RESULTS), "a save wrote old results")?;
        let bytes = figures(printed, "graph_bytes").into_iter().max();
        ensure(bytes <= Some(MOST_GRAPH_BYTES), "a save wrote old graphs")?;
        most = most.max(bytes.unwrap_or(0));
    }
    let [a, b] = [small, large].map(|printed| figures(printed, "bytes"));
    ensure(a == b, "evidence and results grow with the graph")?;
    let results = a.iter().max().unwrap_or(&0);
    Ok(format!(
        "{LONG} saves, at most {results} bytes of evidence and results each, the same in a graph \
         ten times as large, and at most {most} of graph"
    ))
}
/// Processes that die in the middle of a save. A complete one follows, and must
/// find exactly what was saved.
fn die_and_go_on(shown: &mut Demonstration<'_>) -> Outcome<Saved> {
    let mut saved = Saved::at(shown.ticks);
    for (deaths, unpublished) in DEATHS {
        for (point, number) in deaths {
            let printed = processes::die(shown.directory, PER_SAVE, point, *number)?;
            shown.printed += &printed;
            saved.follow_killed(&printed)?;
        }
        // The second of a pair does not get as far as learning.
        let learned = saved.possible - shown.ticks;
        ensure(learned == PER_SAVE, "it did not die while catching up")?;
        let is_lost = saved.complete < saved.possible;
        ensure(is_lost == (deaths[0].0 == "value"), "it died elsewhere")?;
        let complete = saved.complete;
        let next = shown.run("learn", &[MAIN, "1", "1"])?;
        let is_found = opened(&next)? == (complete, unpublished);
        ensure(is_found, "it did not find what was saved")?;
        saved.follow(&next)?;
        shown.ticks = saved.complete;
    }
    Ok(saved)
}
/// Kill processes at random moments, by hand, since where they die depends on
/// the machine. A complete one follows only half of the time, so that some are
/// killed while they make up for the one before.
pub fn random_kills(directory: &Path, size: &str, count: u64) -> Outcome<()> {
    fs::create_dir(directory)?;
    processes::run(directory, "create", &[size], Stdio::piped())?;
    let mut shown = Demonstration {
        directory,
        printed: String::new(),
        ticks: 0,
    };
    let mut saved = Saved::at(0);
    let mut whole = Duration::from_millis(100);
    for started in 0..count {
        let random = RandomState::new().hash_one(started);
        let wait = whole.mul_f64((random % 1200) as f64 / 1e3);
        let (printed, is_killed) = processes::kill_after(directory, 2 * PER_SAVE, PER_SAVE, wait)?;
        shown.printed += &printed;
        let found = match is_killed {
            true => saved.follow_killed(&printed),
            false => saved.follow(&printed),
        };
        found.map_err(|e| format!("{e}, after waiting {wait:?}"))?;
        if (random >> 32).is_multiple_of(2) {
            let start = Instant::now();
            saved.follow(&shown.run("learn", &[MAIN, "9", &PER_SAVE.to_string()])?)?;
            whole = start.elapsed();
        }
    }
    saved.follow(&shown.run("history", &[MAIN])?)?;
    println!(
        "{} of {count} were killed, {} before they had opened. {} saves were cut off before the \
         evidence was there and {} between two graphs",
        saved.killed, saved.unopened, saved.lost, saved.between_graphs
    );
    for line in shown.agrees()? {
        println!("{line}");
    }
    Ok(())
}
/// Three changes to the past and one to the present, each kept as a
/// course on a branch from where it was made. Those to the past are compared
/// and taken back first.
fn branch(shown: &mut Demonstration<'_>) -> Outcome<usize> {
    let ticks = shown.ticks;
    let changes = [
        ["5", "truth", "2.5", "other"],
        // Twice at the same place, so the second must not find the results of
        // the first.
        ["70", "sun", "0", "sunless"],
        ["70", "sun", "1", "sunny"],
    ];
    for change in changes {
        let compared = shown.run("what-if", &change)?;
        let [tick, what, value, name] = change;
        let value = value.parse::<f64>()?.to_bits();
        let asked = format!("change {name} {tick} {what} {value:016x}");
        let is_asked = compared.lines().any(|line| line == asked);
        ensure(is_asked, "something else was changed")?;
        let differs = compared.lines().any(|line| {
            let is_none = line.contains(" predictions 0 ") || line.ends_with(" uses 0");
            line.starts_with("compared ") && !is_none
        });
        ensure(differs, "the change made no difference")?;
        let start = format!("branched {} at {}", change[3], change[0]);
        let is_there = compared.lines().any(|line| line == start);
        ensure(
            is_there,
            "the branch does not start where the change was made",
        )?;
        let read = shown.run("history", &[change[3]])?;
        ensure(opened(&read)?.0 == ticks, "the other course is not whole")?;
        shown.run("learn", &[change[3], "5", "2"])?;
    }
    let fork = shown.run("fork", &["truth", "-4", "trial"])?;
    let start = format!("branched trial at {ticks}");
    let is_there = fork.lines().any(|line| line == start);
    ensure(is_there, "the branch does not start at the last graph")?;
    shown.run("learn", &["trial", "8", "3"])?;
    let main = shown.run("learn", &[MAIN, "8", "3"])?;
    ensure(opened(&main)?.0 == ticks, "another course moved the first")?;
    shown.ticks += 8;
    Ok(changes.len())
}
pub fn run(directory: &Path, size: u64) -> Outcome<()> {
    fs::create_dir(directory)?;
    let [small, large] = ["one", "ten-times"].map(|name| directory.join(name));
    for (directory, size) in [(&small, size), (&large, size * 10)] {
        fs::create_dir(directory)?;
        processes::run(directory, "create", &[&size.to_string()], Stdio::piped())?;
    }
    let mut shown = Demonstration {
        directory: &small,
        printed: String::new(),
        ticks: 0,
    };
    let first = shown.run("learn", &[MAIN, "0", "1"])?;
    ensure(opened(&first)? == (0, 0), "the first graph is not empty")?;
    shown.agrees()?;
    println!("1 create: shown, a graph of about {size} occurrences opened in another process");

    let learned = learn_long(&small)?;
    shown.printed += &learned;
    shown.ticks = LONG;
    shown.agrees()?;
    println!("2 execute: shown, {LONG} ticks, each prediction and error as in the reference");

    let [before, after] = [0, LONG].map(|ticks| inputs(&shown.printed, ticks));
    let (before, after) = (before.ok_or("no graph")?, after.ok_or("no graph")?);
    let is_new = after.len() > before.len() && after.contains(&"tide");
    ensure(is_new, "no input was added")?;
    let graphs = shown.printed.lines().filter(|l| l.starts_with("graph "));
    let weights: BTreeSet<&str> = graphs.filter_map(|l| l.rsplit(' ').next()).collect();
    ensure(weights.len() as u64 == LONG + 1, "a tick taught nothing")?;
    println!(
        "3 learn: shown, weights moved at every tick and {} inputs were added",
        after.len() - before.len()
    );

    let written = persists_only_changes(&learned, &learn_long(&large)?)?;
    println!("4 persist only the changes: shown, {written}");

    let saved = die_and_go_on(&mut shown)?;
    let killed = saved.killed;
    println!(
        "5 stop: shown for processes and not for power, some ended by themselves and {killed} \
         killed themselves with SIGKILL inside a save, {} before the evidence was there and {} \
         between two graphs, one of these while it published what another one had left",
        saved.lost, saved.between_graphs
    );
    println!(
        "6 reopen in another process: shown, after each of {killed} the next one to open found the last \
         complete save and ran nothing again"
    );
    shown.run("learn", &[MAIN, "10", "7"])?;
    shown.ticks += 10;
    shown.agrees()?;
    println!("7 continue: shown, up to tick {}", shown.ticks);

    // Apart from the rest, so that nothing printed before can stand in for it.
    let read = shown.run("history", &[MAIN])?;
    let agreed = reference::compare(&read)?;
    let expected = format!("{MAIN} agrees ticks={} ", shown.ticks);
    let is_whole = agreed.iter().any(|line| line.starts_with(&expected));
    ensure(is_whole, "a revision is missing")?;
    println!(
        "8 reconstruct earlier revisions: shown, {} graphs and the results of {} ticks",
        shown.ticks + 1,
        shown.ticks
    );

    let changes = branch(&mut shown)?;
    println!(
        "9 branch, intervene, compare, roll back: shown, {changes} changes to the past \
         compared, taken back and kept on branches from the graphs they were made at, and one \
         more branch from the last graph. Merging two courses is no part of this"
    );

    for course in [MAIN, "trial", "other", "sunless", "sunny"] {
        shown.run("history", &[course])?;
    }
    let agreed = shown.agrees()?;
    let past = shown.ticks - 8;
    let expected = [
        (MAIN, past + 8),
        ("other", past + 5),
        ("other-tried", past),
        ("sunless", past + 5),
        ("sunless-tried", past),
        ("sunny", past + 5),
        ("sunny-tried", past),
        ("trial", past + 9),
    ];
    let is_same = |(line, (course, ticks)): (&String, (&str, u64))| {
        line.starts_with(&format!("{course} agrees ticks={ticks} "))
    };
    let is_all = agreed.len() == expected.len() && agreed.iter().zip(expected).all(is_same);
    ensure(is_all, "a course is missing or not whole")?;
    println!(
        "10 match an independent reference: shown, {} courses bit for bit",
        agreed.len()
    );
    for line in agreed {
        println!("   {line}");
    }
    Ok(())
}
