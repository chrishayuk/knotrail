//! Runs the learner in processes of its own, kills some of them while they
//! save, and compares everything any of them printed with the reference.
use std::{
    env, fs,
    io::{BufRead, BufReader, Write},
    path::{Path, PathBuf},
    process::{self, Command, Stdio},
    thread,
    time::Duration,
};

const LEARNER: &str = env!("CARGO_BIN_EXE_learner");
/// Ticks between two saves of a process that gets killed. Each has a commit of
/// its own to publish, so a save takes a while.
const PER_SAVE: u64 = 10;
const ENOUGH_ROUNDS: u64 = 60;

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
/// Run a process to its end and add what it printed.
fn run(printed: &mut String, command: &str, directory: &Path, rest: &[&str]) -> String {
    let mut learner = Command::new(LEARNER);
    let output = learner.arg(command).arg(directory).args(rest).output();
    let output = output.unwrap();
    let reason = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{command} {rest:?}: {reason}");
    let text = String::from_utf8(output.stdout).unwrap();
    printed.push_str(&text);
    text
}
/// What the reference says, by a process that opens no graph.
fn compare(printed: &str) -> Result<String, String> {
    let mut child = Command::new(LEARNER)
        .arg("compare")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(printed.as_bytes())
        .unwrap();
    let output = child.wait_with_output().unwrap();
    let text = |bytes| String::from_utf8(bytes).unwrap();
    match output.status.success() {
        true => Ok(text(output.stdout)),
        false => Err(text(output.stderr)),
    }
}
/// Ticks and unpublished graphs that a process found.
fn opened(printed: &str) -> (u64, u64) {
    let line = printed.lines().find(|line| line.starts_with("opened "));
    let words: Vec<_> = line.unwrap().split(' ').collect();
    (words[2].parse().unwrap(), words[4].parse().unwrap())
}
/// The last moment of saving that a process reported.
fn last_moment(lines: &str) -> Option<(&str, u64)> {
    let mut moments = lines.lines().filter_map(|line| {
        let (moment, ticks) = line.split_once(' ')?;
        let is_moment = ["saving", "evidence", "saved"].contains(&moment);
        is_moment.then(|| (moment, ticks.parse().unwrap()))
    });
    moments.next_back()
}
/// Kill a process once it has reported a moment of its second save. Returns
/// what it had printed.
fn kill_at(directory: &Path, moment: &str, wait: Duration) -> String {
    let per_save = PER_SAVE.to_string();
    let mut child = Command::new(LEARNER)
        .arg("learn")
        .arg(directory)
        .args(["main", "1000000", &per_save])
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
    let (mut printed, mut seen) = (String::new(), 0);
    while seen < 2 {
        let line = lines.next().unwrap().unwrap();
        seen += u64::from(line.starts_with(moment));
        printed.push_str(&line);
        printed.push('\n');
    }
    thread::sleep(wait);
    // On Unix this is SIGKILL.
    child.kill().unwrap();
    // Each line is written at once, so none is cut.
    for line in lines.map_while(Result::ok) {
        printed.push_str(&line);
        printed.push('\n');
    }
    child.wait().unwrap();
    printed
}

#[test]
fn a_learner_goes_on_in_other_processes_as_if_it_had_never_ended() {
    let directory = Directory::new("whole");
    let at = directory.0.as_path();
    let mut printed = String::new();
    run(&mut printed, "create", at, &["2000"]);
    run(&mut printed, "learn", at, &["main", "20", "1"]);

    // Some die before their evidence is saved and some before their graphs are.
    let (mut ticks, mut unsaved, mut halfway) = (20, 0, 0);
    for round in 0..ENOUGH_ROUNDS {
        let moment = if round % 2 == 0 { "saving" } else { "evidence" };
        let wait = Duration::from_micros(round % 7 * 700);
        let before_death = kill_at(at, moment, wait);
        printed.push_str(&before_death);
        let (moment, reported) = last_moment(&before_death).unwrap();
        let next = run(&mut printed, "learn", at, &["main", "1", "1"]);
        let (found, waiting) = opened(&next);
        match moment {
            // The save can have finished just before the end.
            "saving" => assert!([reported - PER_SAVE, reported].contains(&found)),
            _ => assert_eq!(found, reported),
        }
        assert!(waiting <= PER_SAVE);
        assert!(found >= ticks);
        unsaved += u64::from(moment == "saving" && found < reported);
        // Some graphs of the save were published and some were not.
        halfway += u64::from((1..PER_SAVE).contains(&waiting));
        ticks = found + 1;
        if round >= 3 && unsaved > 0 && halfway > 0 {
            break;
        }
    }
    assert!(unsaved > 0 && halfway > 0, "{unsaved} {halfway}");

    // Until the tide came and an input was added for it.
    let more = 90_u64.saturating_sub(ticks).max(1).to_string();
    run(&mut printed, "learn", at, &["main", &more, "7"]);
    let read = run(&mut printed, "history", at, &["main"]);
    assert!(read.lines().last().unwrap().contains(",tide:"));
    ticks = opened(&read).0;

    for change in [
        ["5", "truth", "2.5", "other"],
        // Twice at the same place, so the second must not find the results of the
        // first.
        ["70", "sun", "0", "sunless"],
        ["70", "sun", "1", "sunny"],
    ] {
        run(&mut printed, "what-if", at, &change);
        let course = change[3];
        let read = run(&mut printed, "history", at, &[course]);
        assert_eq!(opened(&read).0, ticks);
        run(&mut printed, "learn", at, &[course, "5", "2"]);
    }
    run(&mut printed, "fork", at, &["truth", "-4", "trial"]);
    run(&mut printed, "learn", at, &["trial", "8", "3"]);
    run(&mut printed, "learn", at, &["main", "8", "3"]);
    for course in ["main", "trial", "other", "sunless", "sunny"] {
        run(&mut printed, "history", at, &[course]);
    }

    let agreed = compare(&printed).unwrap();
    let expected = [
        ("main", ticks + 8),
        ("other", ticks + 5),
        ("other-tried", ticks),
        ("sunless", ticks + 5),
        ("sunless-tried", ticks),
        ("sunny", ticks + 5),
        ("sunny-tried", ticks),
        ("trial", ticks + 9),
    ];
    assert_eq!(agreed.lines().count(), expected.len(), "{agreed}");
    for (line, (course, ticks)) in agreed.lines().zip(expected) {
        let start = format!("{course} agrees ticks={ticks} ");
        assert!(line.starts_with(&start), "{line}");
    }
}
#[test]
fn the_reference_notices_one_bit_and_one_missing_tick() {
    let directory = Directory::new("bit");
    let mut printed = String::new();
    run(&mut printed, "create", &directory.0, &["100"]);
    run(&mut printed, "learn", &directory.0, &["main", "9", "3"]);
    assert!(compare(&printed).is_ok());
    let lines: Vec<_> = printed.lines().collect();
    for start in ["step main 4 ", "graph main 4 "] {
        let place = lines.iter().position(|line| line.starts_with(start));
        let place = place.unwrap();
        let mut missing = lines.clone();
        missing.remove(place);
        assert!(compare(&missing.join("\n")).is_err());
        let last = lines[place].rfind(|c: char| c.is_ascii_hexdigit()).unwrap();
        let mut changed = lines[place].to_string();
        let digit = if changed.ends_with('0') { "1" } else { "0" };
        changed.replace_range(last..=last, digit);
        let mut wrong = lines.clone();
        wrong[place] = &changed;
        assert!(compare(&wrong.join("\n")).is_err());
    }
    assert!(compare("").is_err());
}
