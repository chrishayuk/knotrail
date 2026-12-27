//! Running the learner in processes of their own.
use super::{reference, MAIN};
use knotrail_qualify::Outcome;
use std::{
    env, fs,
    io::{BufRead, BufReader},
    path::Path,
    process::{Child, Command, Stdio},
    thread,
    time::Duration,
};

/// Run a command in a process to its end. Returns what it printed.
pub fn run(directory: &Path, command: &str, rest: &[&str], measures: Stdio) -> Outcome<String> {
    let mut learner = Command::new(env::current_exe()?);
    let output = learner.arg(command).arg(directory).args(rest);
    let output = output.stderr(measures).output()?;
    if !output.status.success() {
        let reason = String::from_utf8_lossy(&output.stderr);
        return Err(format!("{command} {rest:?} failed: {reason}").into());
    }
    Ok(String::from_utf8(output.stdout)?)
}
fn start(directory: &Path, ticks: u64, per_save: u64) -> Outcome<Child> {
    let mut learner = Command::new(env::current_exe()?);
    let learner = learner.arg("learn").arg(directory);
    let learner = learner.args([MAIN, &ticks.to_string(), &per_save.to_string()]);
    let learner = learner.stdout(Stdio::piped()).stderr(Stdio::piped());
    Ok(learner.spawn()?)
}
/// What a process had printed, after what was read already, and whether it was
/// killed before it could end. If it failed, this fails with its reason.
fn killed(child: Child, mut printed: String) -> Outcome<(String, bool)> {
    let output = child.wait_with_output()?;
    let code = output.status.code();
    if code.is_some_and(|code| code != 0) {
        let reason = String::from_utf8_lossy(&output.stderr);
        return Err(format!("learn failed: {reason}").into());
    }
    printed += &String::from_utf8(output.stdout)?;
    // The last line can be cut.
    printed.truncate(printed.rfind('\n').map_or(0, |end| end + 1));
    Ok((printed, code.is_none()))
}
/// Let a process learn, and kill it a while after it reported a moment of its
/// first save. Returns what it had printed.
pub fn kill_at(directory: &Path, per_save: u64, moment: &str, wait: Duration) -> Outcome<String> {
    let mut child = start(directory, 1_000_000, per_save)?;
    let output = child.stdout.take().ok_or("no output")?;
    let (mut printed, mut is_dead) = (String::new(), false);
    let mut output = BufReader::new(output);
    while output.read_line(&mut printed)? > 0 {
        let line = printed.lines().next_back().unwrap_or_default();
        if !is_dead && line.starts_with(moment) {
            thread::sleep(wait);
            child.kill()?;
            is_dead = true;
        }
    }
    match killed(child, printed)? {
        (printed, true) => Ok(printed),
        _ => Err("learn ended before it could be killed".into()),
    }
}
/// Let a process learn for a few ticks, and kill it a while after it was
/// started, wherever it is. Returns what it had printed, and whether it was
/// killed in time.
pub fn kill_after(
    directory: &Path,
    ticks: u64,
    per_save: u64,
    wait: Duration,
) -> Outcome<(String, bool)> {
    let mut child = start(directory, ticks, per_save)?;
    thread::sleep(wait);
    child.kill()?;
    killed(child, String::new())
}
/// Learn at one size, print what it took and compare all of it.
pub fn measure(directory: &Path, size: &str, ticks: &str, all: bool) -> Outcome<()> {
    fs::create_dir(directory)?;
    let phases: [(&str, &str, &[&str]); 6] = [
        ("create", "create", &[size]),
        ("learn in the first process", "learn", &[MAIN, ticks, "1"]),
        ("learn after a restart", "learn", &[MAIN, ticks, "1"]),
        ("save all ticks at once", "learn", &[MAIN, ticks, ticks]),
        ("ask for every result", "learn", &[MAIN, ticks, "1", "all"]),
        ("history", "history", &[MAIN]),
    ];
    let mut printed = String::new();
    for (phase, command, rest) in phases {
        if all || !rest.contains(&"all") {
            eprintln!("-- {phase}");
            printed += &run(directory, command, rest, Stdio::inherit())?;
        }
    }
    for line in reference::compare(&printed)? {
        println!("{line}");
    }
    Ok(())
}
