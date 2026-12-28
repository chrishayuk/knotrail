#![cfg(all(
    feature = "compute",
    feature = "sqlite",
    target_os = "macos",
    target_arch = "aarch64"
))]
//! Stops a recovery, or lets it fail, at every single system call with which it changes
//! files. This says nothing about a loss of power.
#[allow(dead_code)]
#[path = "stored/calls.rs"]
mod calls;
#[path = "stored/named.rs"]
mod named;
#[allow(dead_code)]
mod saved;
mod stored;

use calls::Fault;
use knotrail::ordered2::*;
use named::reorder;
use std::{
    fs,
    os::unix::{fs::PermissionsExt, process::ExitStatusExt},
    path::Path,
};
use stored::*;

/// A repository with two segments and a pack, whose segments are out of order.
fn damaged() -> Scratch {
    let sample = Sample::new();
    let scratch = Scratch::new("recovery");
    drop(sample.publish(&scratch.file()));
    reorder(&scratch.file(), "knotrail_segment", &[1, 0]);
    scratch
}
fn recover(dir: &Path) -> Result<(), Failure> {
    let (_, recovered) = Repository::recover(&dir.join("graph"), &backup_in(dir))?;
    assert_eq!(recovered.segments, 2);
    Ok(())
}
/// It can be read from the moment it has its name, also where nobody can write.
fn look_only(dir: &Path, new: &Path) {
    let was = fs::metadata(dir).unwrap().permissions();
    fs::set_permissions(dir, fs::Permissions::from_mode(0o555)).unwrap();
    let read = Repository::look(new, check_all);
    fs::set_permissions(dir, was).unwrap();
    assert_eq!(read.unwrap(), Sample::new().before());
}
/// The original has not changed. The new one is not there, or is whole and says what it
/// is. Then the same call makes it.
fn check(files: &Scratch, dir: &Path, is_reported: bool) {
    let same = |dir: &Path| fs::read(dir.join("graph")).unwrap();
    assert!(same(&files.0) == same(dir));
    let new = backup_in(dir);
    let is_there = new.exists();
    assert!(is_there || !is_reported, "reported and lost");
    if is_there {
        look_only(dir, &new);
    } else {
        recover(dir).unwrap();
    }
    assert_eq!(complete(&new), Sample::new().before());
    let repo = Repository::open(&new, Durability::Device).unwrap();
    let store = repo.load(Verify::Now).unwrap();
    assert_eq!(repo.check_heads(&store, LIMIT).unwrap().len(), 1);
    assert!(same(&files.0) == same(dir));
}
/// What a copy of this test does until it is stopped.
#[test]
fn a_recovery_that_is_stopped() {
    let Some(told) = told() else { return };
    let [how, at, dir] = &told[..] else {
        panic!("{told:?}")
    };
    let fault = match &how[..] {
        "kill" => Fault::Kill,
        "tear" => Fault::Tear,
        _ => Fault::None,
    };
    let (out, names) = calls::with(fault, at.parse().unwrap(), || {
        recover(Path::new(dir))?;
        calls::aside(|| println!("done"));
        Ok::<(), Failure>(())
    });
    out.unwrap();
    println!("calls {}", names.join(","));
}
fn stopped(how: &str, at: usize, dir: &Path) -> (Option<i32>, String) {
    let tell = [how, &at.to_string(), dir.to_str().unwrap()];
    let out = again("a_recovery_that_is_stopped", &tell).output().unwrap();
    (out.status.signal(), String::from_utf8(out.stdout).unwrap())
}
#[test]
fn a_recovered_repository_is_there_or_not_wherever_the_process_stops() {
    let files = damaged();
    let (signal, said) = stopped("count", 0, &files.copy("counted").0);
    assert_eq!(signal, None);
    let names = said.lines().find_map(|l| l.strip_prefix("calls "));
    let names: Vec<_> = names.unwrap().split(',').collect();
    assert!(names.contains(&"full sync") && names.contains(&"pwrite"));
    for (at, name) in names.iter().enumerate() {
        for how in ["kill", "tear"] {
            if how == "tear" && !name.ends_with("write") {
                continue;
            }
            let scratch = files.copy("stopped");
            let (signal, said) = stopped(how, at, &scratch.0);
            assert_eq!(signal, Some(libc::SIGKILL), "{how} {at} {name}: {said}");
            check(&files, &scratch.0, said.contains("done"));
        }
    }
}
#[test]
fn failing_calls_of_a_recovery_are_reported() {
    let files = damaged();
    let run = |fault, at, dir: &Path| calls::with(fault, at, || recover(dir));
    // SQLite does some things only once in a process.
    run(Fault::None, 0, &files.copy("counted").0).0.unwrap();
    let (_, names) = run(Fault::None, 0, &files.copy("counted").0);
    let mut refused = 0;
    for fault in [Fault::Fail(libc::EIO), Fault::FailFrom(libc::ENOSPC)] {
        for at in 0..names.len() {
            let scratch = files.copy("failed");
            let (out, _) = run(fault, at, &scratch.0);
            refused += usize::from(out.is_err());
            check(&files, &scratch.0, out.is_ok());
        }
    }
    assert!(refused > 0);
}
