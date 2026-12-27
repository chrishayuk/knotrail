//! Lets the learner show the ten steps of goal 6 in processes of its own, and
//! checks that its reference would notice a difference.
use std::{
    env, fs,
    io::Write,
    path::{Path, PathBuf},
    process::{self, Command, Output, Stdio},
};

const LEARNER: &str = env!("CARGO_BIN_EXE_learner");

struct Directory(PathBuf);
impl Directory {
    fn new(name: &str) -> Self {
        let path = env::temp_dir().join(format!("knotrail-learner-{name}-{}", process::id()));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
}
impl Drop for Directory {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
/// What a process printed, or why it failed.
fn said(output: Output) -> Result<String, String> {
    let text = |bytes| String::from_utf8(bytes).unwrap();
    match output.status.success() {
        true => Ok(text(output.stdout)),
        false => Err(text(output.stderr)),
    }
}
fn run(command: &str, directory: &Path, rest: &[&str]) -> String {
    let mut learner = Command::new(LEARNER);
    let output = learner.arg(command).arg(directory).args(rest).output();
    said(output.unwrap()).unwrap()
}
fn compare(printed: &str) -> Result<String, String> {
    let mut child = Command::new(LEARNER)
        .arg("compare")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = child.stdin.take().unwrap();
    input.write_all(printed.as_bytes()).unwrap();
    drop(input);
    said(child.wait_with_output().unwrap())
}

#[test]
fn all_ten_steps_of_goal_six() {
    let directory = Directory::new("steps");
    let printed = run("demonstrate", &directory.0.join("new"), &["500"]);
    println!("{printed}");
    let steps: Vec<&str> = printed.lines().filter(|l| !l.starts_with(' ')).collect();
    assert_eq!(steps.len(), 10);
    for (number, step) in (1..).zip(steps) {
        let state = if number == 9 { "partly shown" } else { "shown" };
        let (name, found) = step.split_once(": ").unwrap();
        assert!(name.starts_with(&format!("{number} ")), "{step}");
        assert!(found.starts_with(state), "{step}");
    }
}
#[test]
fn the_reference_notices_one_bit_and_one_missing_tick() {
    let directory = Directory::new("bit");
    run("create", &directory.0, &["100"]);
    let printed = run("learn", &directory.0, &["main", "9", "3"]);
    assert!(compare(&printed).is_ok());
    let lines: Vec<_> = printed.lines().collect();
    for start in ["step main 4 ", "graph main 4 "] {
        let place = lines.iter().position(|line| line.starts_with(start));
        let place = place.unwrap();
        let mut missing = lines.clone();
        missing.remove(place);
        assert!(compare(&missing.join("\n")).is_err());
        let mut changed = lines[place].to_string();
        let digit = if changed.pop() == Some('0') { '1' } else { '0' };
        changed.push(digit);
        let mut wrong = lines.clone();
        wrong[place] = &changed;
        assert!(compare(&wrong.join("\n")).is_err());
    }
    assert!(compare("").is_err());
}
