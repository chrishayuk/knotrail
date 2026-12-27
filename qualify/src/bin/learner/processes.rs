//! Running the learner in processes of their own.
use super::{reference, MAIN};
use knotrail_qualify::Outcome;
use std::{
    env, fs,
    io::{BufRead, BufReader},
    path::Path,
    process::{Command, Stdio},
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
/// Let a process learn, and kill it a while after it reported a moment of its
/// first save. Returns what it had printed.
pub fn kill(directory: &Path, per_save: u64, moment: &str, wait: Duration) -> Outcome<String> {
    let mut child = Command::new(env::current_exe()?)
        .arg("learn")
        .arg(directory)
        .args([MAIN, "1000000", &per_save.to_string()])
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    let output = child.stdout.take().ok_or("no output")?;
    let (mut printed, mut is_dead) = (String::new(), false);
    // Each line is written at once, so none is cut.
    for line in BufReader::new(output).lines() {
        let line = line?;
        printed.push_str(&line);
        printed.push('\n');
        if !is_dead && line.starts_with(moment) {
            thread::sleep(wait);
            // On Unix this is SIGKILL.
            child.kill()?;
            is_dead = true;
        }
    }
    child.wait()?;
    match is_dead {
        true => Ok(printed),
        false => Err("a process ended by itself".into()),
    }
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
