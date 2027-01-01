#![cfg(all(
    feature = "compute",
    feature = "dense",
    target_os = "macos",
    target_arch = "aarch64"
))]
//! Stops the process, or fails, at every system call while later commits are written as
//! changes, joined, and taken out of an index. As `storage_steps.rs` does for all others.
#[allow(dead_code)]
#[path = "stored/calls.rs"]
mod calls;
mod stored;

use calls::Fault;
use knotrail::{ordered2::*, Pin};
use std::{fs, os::unix::process::ExitStatusExt, path::Path};
use stored::*;

/// Commits before the work, and those that the work adds. The second one makes a join due.
const BEFORE: usize = 14;
const MORE: usize = 3;

fn edits(n: usize) -> [Edit; 2] {
    [
        put(1 + n as u64 * 7 % NODES, 100 + n as i64),
        put(90, n as i64),
    ]
}
/// The tips after each commit, which are always the same.
struct Line {
    files: Scratch,
    tips: Vec<Pin>,
}
fn publish(repo: &mut Repository, n: usize) -> Result<Pin, Failure> {
    let store = repo.load(Verify::OnRead)?;
    let tip = repo.head(MAIN)?.unwrap();
    let next = commit(&store, &[tip], &edits(n))?;
    repo.publish(MAIN, &next, &[])?;
    Ok(next.pin())
}
impl Line {
    fn new() -> Self {
        let live = Scratch::new("changes");
        let mut repo = Repository::create(&live.file(), Durability::Device).unwrap();
        let nodes: Vec<_> = (1..=NODES).map(|id| put(id, 0)).collect();
        let first = commit(&Store::new(), &[], &nodes).unwrap();
        repo.publish(MAIN, &first, &[]).unwrap();
        let store = repo.load(Verify::Now).unwrap();
        repo.compact_dense(&store, &[], LIMIT).unwrap();
        for path in repo.unreferenced().unwrap() {
            fs::remove_file(path).unwrap();
        }
        let mut tips: Vec<Pin> = (0..BEFORE)
            .map(|n| publish(&mut repo, n).unwrap())
            .collect();
        let files = live.copy("changes");
        tips.extend((0..MORE).map(|n| publish(&mut repo, BEFORE + n).unwrap()));
        Self { files, tips }
    }
    /// Commits until all are there, with an index that goes and comes back before the last.
    fn work(&self, dir: &Path, done: &mut dyn FnMut()) -> Result<(), Failure> {
        let mut repo = Repository::open(&dir.join("graph"), Durability::Device)?;
        loop {
            let at = self.at(&repo);
            if at + 1 == self.tips.len() {
                return Ok(());
            }
            if at + 2 == self.tips.len() {
                repo.drop_index(Derived::Owners)?;
                repo.build_index(Derived::Owners, LIMIT)?;
            }
            assert_eq!(publish(&mut repo, at + 1)?, self.tips[at + 1]);
            calls::aside(&mut *done);
        }
    }
    fn at(&self, repo: &Repository) -> usize {
        let tip = repo.head(MAIN).unwrap().unwrap();
        self.tips.iter().position(|is| *is == tip).unwrap()
    }
    /// Which commit is the last, after reading all of them in both ways.
    fn check(&self, dir: &Path) -> usize {
        let repo = quick(&dir.join("graph")).unwrap();
        check_all(&repo).unwrap();
        assert_eq!(repo.damaged_blocks().unwrap(), []);
        self.at(&repo)
    }
}

/// What a copy of this test does until it is stopped.
#[test]
fn a_process_that_is_stopped() {
    let Some(told) = told() else { return };
    let [how, at, dir] = &told[..] else {
        panic!("{told:?}")
    };
    let fault = match &how[..] {
        "kill" => Fault::Kill,
        "tear" => Fault::Tear,
        _ => Fault::None,
    };
    let line = Line::new();
    let run = || line.work(Path::new(dir), &mut || println!("done"));
    let (out, names) = calls::with(fault, at.parse().unwrap(), run);
    out.unwrap();
    println!("calls {}", names.join(","));
}
fn stopped(how: &str, at: usize, dir: &Path) -> (Option<i32>, String) {
    let tell = [how, &at.to_string(), dir.to_str().unwrap()];
    let out = again("a_process_that_is_stopped", &tell).output().unwrap();
    (out.status.signal(), String::from_utf8(out.stdout).unwrap())
}
/// Every second call, beginning with the first or the second, so that two tests share them.
fn stop(from: usize) {
    let line = Line::new();
    let counted = line.files.copy("counted");
    let (signal, said) = stopped("count", 0, &counted.0);
    assert_eq!(signal, None);
    assert_eq!(line.check(&counted.0), BEFORE + MORE - 1);
    let names = said.lines().find_map(|l| l.strip_prefix("calls "));
    let names: Vec<_> = names.unwrap().split(',').collect();
    for (at, name) in names.iter().enumerate().skip(from).step_by(2) {
        for how in ["kill", "tear"] {
            if how == "tear" && !name.ends_with("write") {
                continue;
            }
            let scratch = line.files.copy("stopped");
            let (signal, said) = stopped(how, at, &scratch.0);
            assert_eq!(signal, Some(libc::SIGKILL), "{how} {at} {name}: {said}");
            // Whatever was reported is there, and at most one more.
            let (reported, found) = (said.matches("done").count(), line.check(&scratch.0));
            let found = found + 1 - BEFORE;
            assert!(
                found == reported || found == reported + 1,
                "{how} {at} {name}"
            );
            line.work(&scratch.0, &mut || ()).unwrap();
            assert_eq!(line.check(&scratch.0), BEFORE + MORE - 1);
        }
    }
}
#[test]
fn changes_lose_nothing_wherever_the_process_stops() {
    stop(0);
}
#[test]
fn changes_lose_nothing_wherever_the_process_stops_in_between() {
    stop(1);
}
fn fail(fault: Fault) {
    let line = Line::new();
    let counted = line.files.copy("counted");
    let run = |fault, at, dir: &Path| {
        let mut reported = 0;
        let (out, names) = calls::with(fault, at, || line.work(dir, &mut || reported += 1));
        (out, names, reported)
    };
    // SQLite does some things only once in a process.
    run(Fault::None, 0, &counted.0).0.unwrap();
    let fresh = line.files.copy("counted");
    let names = run(Fault::None, 0, &fresh.0).1;
    let mut refused = 0;
    for at in 0..names.len() {
        let scratch = line.files.copy("failed");
        let (out, _, reported) = run(fault, at, &scratch.0);
        refused += usize::from(out.is_err());
        let found = line.check(&scratch.0) + 1 - BEFORE;
        assert!(
            found == reported || found == reported + 1,
            "{at} {}",
            names[at]
        );
        line.work(&scratch.0, &mut || ()).unwrap();
        assert_eq!(line.check(&scratch.0), BEFORE + MORE - 1);
    }
    assert!(refused > 0);
}
#[test]
fn a_call_that_fails_is_reported_and_loses_nothing() {
    fail(Fault::Fail(libc::EIO));
}
#[test]
fn a_full_disk_is_reported_and_loses_nothing() {
    fail(Fault::FailFrom(libc::ENOSPC));
}
