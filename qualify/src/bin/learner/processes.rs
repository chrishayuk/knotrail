//! Running the learner in processes of their own.
use super::{reference, MAIN};
use knotrail_qualify::Outcome;
use std::{
    env, fs,
    path::Path,
    process::{Command, Output, Stdio},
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
/// What a process had printed, and whether it was killed before it could end.
/// If it failed, this fails with its reason.
fn ended(output: Output) -> Outcome<(String, bool)> {
    let code = output.status.code();
    if code.is_some_and(|code| code != 0) {
        let reason = String::from_utf8_lossy(&output.stderr);
        return Err(format!("learning failed: {reason}").into());
    }
    let mut printed = String::from_utf8(output.stdout)?;
    // The last line can be cut.
    printed.truncate(printed.rfind('\n').map_or(0, |end| end + 1));
    Ok((printed, code.is_none()))
}
/// Let a process learn that dies by itself at a point of its only save, or while
/// it publishes what another one left. Returns what it had printed.
pub fn die(directory: &Path, ticks: u64, point: &str, number: u64) -> Outcome<String> {
    let mut learner = Command::new(env::current_exe()?);
    let learner = learner.arg("die").arg(directory);
    let learner = learner.args([&ticks.to_string(), point, &number.to_string()]);
    match ended(learner.output()?)? {
        (printed, true) => Ok(printed),
        _ => Err("the process did not die".into()),
    }
}
/// Let a process learn, and kill it a while after it was started, wherever it
/// is. Returns what it had printed, and whether it was killed in time.
pub fn kill_after(
    directory: &Path,
    ticks: u64,
    per_save: u64,
    wait: Duration,
) -> Outcome<(String, bool)> {
    let mut learner = Command::new(env::current_exe()?);
    let learner = learner.arg("learn").arg(directory);
    let learner = learner.args([MAIN, &ticks.to_string(), &per_save.to_string()]);
    let learner = learner.stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = learner.spawn()?;
    thread::sleep(wait);
    // On Unix this is SIGKILL.
    child.kill()?;
    ended(child.wait_with_output()?)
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
