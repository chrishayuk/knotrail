#![cfg(all(feature = "ordered2", feature = "sqlite"))]
//! A repository made of commits that somebody has. Whatever has its name is
//! complete, and a reader can open it.
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
#[allow(dead_code)]
#[path = "stored/calls.rs"]
mod calls;
mod stored;

use knotrail::{ordered2::*, Error, Pin};
use std::{fs, io, path::Path, thread};
use stored::*;

fn branches(sample: &Sample) -> Vec<(String, Pin)> {
    sample.before().into_iter().collect()
}
fn notes() -> [Note; 1] {
    let (kind, data) = ("why".into(), b"because".to_vec());
    [Note { kind, data }]
}
fn restore(sample: &Sample, file: &Path) -> Result<(), Failure> {
    Repository::restore(file, &sample.store, &branches(sample), &notes(), LIMIT)
}
/// Only read, which repairs nothing that a stopped process left.
fn read(file: &Path) -> Heads {
    let read = Repository::look(file, |repository| {
        assert_eq!(repository.notes("why")?, [notes()[0].data.clone()]);
        check_all(repository)
    });
    read.unwrap()
}
fn is_taken(out: Result<(), Failure>) -> bool {
    matches!(out, Err(Failure::Io(e)) if e.kind() == io::ErrorKind::AlreadyExists)
}
fn names(dir: &Path) -> Vec<String> {
    let names = fs::read_dir(dir).unwrap().map(|e| e.unwrap().file_name());
    names.map(|name| name.into_string().unwrap()).collect()
}
#[test]
fn a_restored_repository_is_a_file_and_a_pack() {
    let sample = Sample::new();
    let scratch = Scratch::new("restored");
    restore(&sample, &scratch.file()).unwrap();
    let names = names(&scratch.0);
    assert_eq!(names.len(), 2, "{names:?}");
    assert_eq!(read(&scratch.file()), sample.before());
    assert!(is_taken(restore(&sample, &scratch.file())));
    // Others can go on with it.
    let mut repo = quick(&scratch.file()).unwrap();
    repo.publish(MAIN, &sample.next, &[]).unwrap();
    assert_eq!(check_all(&repo).unwrap(), sample.after());
}
#[test]
fn a_branch_that_is_named_twice_is_refused() {
    let sample = Sample::new();
    let scratch = Scratch::new("twice");
    let branches = [sample.main.pin(), sample.side.pin()].map(|tip| (MAIN.into(), tip));
    let refused = Repository::restore(&scratch.file(), &sample.store, &branches, &[], LIMIT);
    assert!(matches!(refused, Err(Failure::Graph(Error::Stale))));
    assert!(names(&scratch.0).is_empty());
}
/// Somebody takes the name after it was found free.
#[test]
fn a_file_that_appears_meanwhile_is_not_replaced() {
    let sample = Sample::new();
    let is_kept = (0..100).any(|_| {
        let scratch = Scratch::new("appears");
        thread::scope(|scope| {
            let made = scope.spawn(|| restore(&sample, &scratch.file()));
            while names(&scratch.0).is_empty() && !made.is_finished() {}
            let taken = fs::File::create_new(scratch.file());
            let made = made.join().unwrap();
            if taken.is_ok() {
                assert_eq!(fs::read(scratch.file()).unwrap(), b"");
                assert!(is_taken(made));
            }
            taken.is_ok()
        })
    });
    assert!(is_kept);
}

// ---- Stops and failures ----

/// Told where to stop while it restores.
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
#[test]
fn a_process_that_restores() {
    let Some(told) = told() else { return };
    let sample = Sample::new();
    let run = || restore(&sample, Path::new(&told[1]));
    let at = told[0].parse().unwrap();
    calls::with(calls::Fault::Kill, at, run).0.unwrap();
}
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
#[test]
fn a_restored_repository_can_be_read_or_is_not_there_wherever_the_process_stops() {
    let sample = Sample::new();
    let (mut without, mut with) = (0, 0);
    for at in 0.. {
        let scratch = Scratch::new("stopped-restoring");
        let file = scratch.file();
        let tell = [&at.to_string(), file.to_str().unwrap()];
        let out = again("a_process_that_restores", &tell).output().unwrap();
        if scratch.file().exists() {
            with += 1;
        } else {
            without += 1;
            restore(&sample, &scratch.file()).unwrap();
        }
        assert_eq!(read(&scratch.file()), sample.before(), "stopped at {at}");
        if out.status.success() {
            break;
        }
    }
    println!("{without} without a repository, {with} with one");
    assert!(without > 0 && with > 1);
}
/// The disk says that it wrote, and wrote something else. That shows only when it is
/// read back.
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
#[test]
fn what_does_not_come_back_gets_no_name() {
    let sample = Sample::new();
    let mut refused = 0;
    for at in 0.. {
        let scratch = Scratch::new("garbled");
        let run = || restore(&sample, &scratch.file());
        let (out, calls) = calls::with(calls::Fault::Garble, at, run);
        if calls.len() <= at {
            break;
        }
        match out {
            Ok(()) => assert_eq!(read(&scratch.file()), sample.before(), "{at}"),
            Err(e) => {
                assert!(names(&scratch.0).is_empty(), "{at}: {e}");
                refused += 1;
            }
        }
    }
    assert!(refused > 0);
}
/// Only the last sync can fail while the repository is there, and that says so.
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
#[test]
fn a_failed_call_leaves_nothing_or_says_that_it_is_complete() {
    let sample = Sample::new();
    let mut complete = 0;
    for fault in [
        calls::Fault::Fail(libc::EIO),
        calls::Fault::FailFrom(libc::ENOSPC),
    ] {
        for at in 0.. {
            let scratch = Scratch::new("failed-restoring");
            let run = || restore(&sample, &scratch.file());
            let (out, names) = calls::with(fault, at, run);
            if names.len() <= at {
                break;
            }
            assert!(out.is_err() || scratch.file().exists());
            if scratch.file().exists() {
                assert_eq!(read(&scratch.file()), sample.before(), "{fault:?} {at}");
            }
            if let (Err(e), true) = (out, scratch.file().exists()) {
                assert!(
                    e.to_string().contains("it is complete"),
                    "{fault:?} {at}: {e}"
                );
                complete += 1;
            }
        }
    }
    assert!(complete > 0);
}
