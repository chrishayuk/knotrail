#![cfg(all(
    feature = "compute",
    feature = "sqlite",
    target_os = "macos",
    target_arch = "aarch64"
))]
//! Stops the process, or fails, at every single system call with which the
//! engine and SQLite change files. This says nothing about a loss of power.
#[allow(dead_code)]
#[path = "stored/calls.rs"]
mod calls;
#[allow(dead_code)]
mod saved;
mod stored;

use calls::Fault;
use knotrail::{
    compute::{
        tables::{self, Failed},
        Session, Sessions, Unopened,
    },
    ordered2::*,
    Pin,
};
use std::{os::unix::process::ExitStatusExt, path::Path, sync::Arc};
use stored::*;

/// What each kind of work starts from.
struct Start {
    sample: Sample,
    /// The graph that the saved session runs on.
    store: Store<'static>,
    tip: Pin,
    /// Another graph, for the ticks after the one that a save adds.
    next: Pin,
}
impl Start {
    fn new() -> Self {
        let mut store = Store::new();
        let tip = saved::graph(&mut store);
        let edit = Edit::PutNode(saved::NODES + 1, Body::new("Sum", 1, &[]).unwrap());
        let next = commit(&store, &[tip], &[edit]).unwrap();
        let next = next.admit(&mut store).unwrap();
        Self {
            sample: Sample::new(),
            store,
            tip,
            next,
        }
    }
    /// A repository and a saved session, both as a stopped process leaves them.
    fn files(&self) -> Scratch {
        let left = self.sample.left_behind("steps");
        let live = Scratch::new("steps");
        let file = live.0.join(SAVED);
        let mut repo = Repository::create(&file, Durability::Device).unwrap();
        repo.compact(&self.store, &[self.tip, self.next], 9)
            .unwrap();
        let sessions = Sessions::of(&mut repo, saved::Bytes, saved::ROOMY).unwrap();
        let mut session = self.session(TICKS);
        sessions
            .save_on(&mut repo, saved::NAME, Some(BRANCH), &mut session)
            .unwrap();
        copy_files(&live.0, &left.0);
        assert!(left.0.join(format!("{SAVED}-wal")).exists());
        left
    }
    fn graph(&self) -> Graph<'_> {
        Graph::open(&self.store, self.tip).unwrap()
    }
    fn session(&self, ticks: u64) -> Session<saved::Sums> {
        saved::observed(&self.graph(), 1..=ticks)
    }
    /// Opens, works, says that the work was reported as done, and closes.
    fn work(&self, work: Work, dir: &Path, done: impl FnOnce()) -> Result<(), Failure> {
        if work == Work::Save {
            let stored = |failed| match failed {
                Failed::Store(failure) => failure,
                other => panic!("{other:?}"),
            };
            let mut repo = Repository::open(&dir.join(SAVED), Durability::Device)?;
            let sessions = Sessions::of(&mut repo, saved::Bytes, saved::ROOMY)?;
            let sessions = Arc::new(sessions);
            let opened = sessions.open(&repo, saved::NAME, saved::Sums, &self.store, saved::LIMITS);
            let opened = opened.map_err(|e| match e {
                Unopened::Saved(failed) => stored(failed),
                other => panic!("{other:?}"),
            })?;
            let mut session = opened.expect("a saved session is never missing");
            let g = self.graph();
            session.observe(&g, [(1, TICKS + 1)]).unwrap();
            // The branch goes on to another graph with the session.
            let next = Graph::open(&self.store, self.next).unwrap();
            session.revise_from(&next, TICKS + 1, None).unwrap();
            sessions
                .save_on(&mut repo, saved::NAME, Some(BRANCH), &mut session)
                .map_err(stored)?;
            calls::aside(done);
            return Ok(());
        }
        let mut repo = Repository::open(&dir.join("graph"), Durability::Device)?;
        self.sample.act(&mut repo, work, dir)?;
        calls::aside(done);
        Ok(())
    }
    /// Everything that was there before is there and complete. Returns whether
    /// the work took effect, as far as that shows.
    fn check(&self, dir: &Path, work: Work) -> bool {
        if work != Work::Save {
            return self.sample.check(dir);
        }
        let mut repo = Repository::open(&dir.join(SAVED), Durability::Device).unwrap();
        let sessions = Arc::new(Sessions::of(&mut repo, saved::Bytes, saved::ROOMY).unwrap());
        let opened = sessions.open(&repo, saved::NAME, saved::Sums, &self.store, saved::LIMITS);
        let mut session = opened.unwrap().unwrap();
        assert_eq!(sessions.rejected(), 0);
        let ticks = session.ticks();
        // The branch moved with the session or not at all.
        assert_eq!(repo.head(BRANCH).unwrap(), Some(session.revision()));
        assert_eq!(session.revision() == self.next, ticks > TICKS);
        assert!(ticks == TICKS || ticks == TICKS + 1, "{ticks}");
        let tip = Graph::open(&self.store, session.revision()).unwrap();
        session.settle(&tip).unwrap();
        assert_eq!(saved::live(&session), saved::live(&self.session(ticks)));
        let mut db = rusqlite::Connection::open(dir.join(SAVED)).unwrap();
        let tx = db.transaction().unwrap();
        drop(tables::audit(&tx, &repo.lineage(), saved::NAME).unwrap());
        ticks > TICKS
    }
    /// Whatever was reported as done is there.
    fn check_reported(&self, dir: &Path, work: Work, is_after: bool) {
        assert_eq!(is_after, work.shows(), "reported and lost");
        if work == Work::Backup {
            assert_eq!(complete(&backup_in(dir)), self.sample.before());
        }
    }
    /// The same again, by somebody who first looks how far it came.
    fn retry(&self, dir: &Path, work: Work, is_after: bool) {
        if work != Work::Save {
            return self.sample.retry(work, dir, is_after);
        }
        if !is_after {
            self.work(work, dir, || ()).unwrap();
        }
        assert_eq!(self.check(dir, work), work.shows());
    }
}
const TICKS: u64 = 2;
/// The repository with the session.
const SAVED: &str = "sessions";
const BRANCH: &str = "main";
const FAILURES: [Fault; 3] = [
    Fault::Fail(libc::EIO),
    Fault::FailFrom(libc::ENOSPC),
    Fault::FailAlike(libc::EIO),
];

/// What a copy of these tests does until it is stopped.
#[test]
fn a_process_that_is_stopped() {
    let Some(told) = told() else { return };
    let [work, how, at, dir] = &told[..] else {
        panic!("{told:?}")
    };
    let fault = match &how[..] {
        "kill" => Fault::Kill,
        "tear" => Fault::Tear,
        _ => Fault::None,
    };
    let start = Start::new();
    let work = Work::ALL[work.parse::<usize>().unwrap()];
    let run = || start.work(work, Path::new(dir), || println!("done"));
    let (out, names) = calls::with(fault, at.parse().unwrap(), run);
    out.unwrap();
    println!("calls {}", names.join(","));
}
/// Work in a process that stops at one call. Returns what it said.
fn stopped(work: Work, how: &str, at: usize, dir: &Path) -> (Option<i32>, String) {
    let tell = [&(work as usize).to_string(), how, &at.to_string()];
    let tell = [&tell[..], &[dir.to_str().unwrap()]].concat();
    let test = "a_process_that_is_stopped";
    let out = again(test, &tell).output().unwrap();
    let said = String::from_utf8(out.stdout).unwrap();
    (out.status.signal(), said)
}
/// Stop at every call, just before it and in the middle of what it writes.
fn stop_everywhere(work: Work) {
    let start = Start::new();
    let files = start.files();
    let counted = files.copy("counted");
    let (signal, said) = stopped(work, "count", 0, &counted.0);
    assert_eq!(signal, None);
    let names = said.lines().find_map(|l| l.strip_prefix("calls "));
    let names: Vec<_> = names.unwrap().split(',').collect();
    assert!(names.contains(&"full sync") && names.contains(&"pwrite"));
    let (mut points, mut took_effect, mut unreported) = (0, 0, 0);
    for (at, name) in names.iter().enumerate() {
        for how in ["kill", "tear"] {
            if how == "tear" && !name.ends_with("write") {
                continue;
            }
            let scratch = files.copy("stopped");
            let (signal, said) = stopped(work, how, at, &scratch.0);
            assert_eq!(signal, Some(libc::SIGKILL), "{how} {at} {name}: {said}");
            let was_reported = said.contains("done");
            let is_after = start.check(&scratch.0, work);
            points += 1;
            took_effect += usize::from(is_after);
            unreported += usize::from(is_after && !was_reported);
            if was_reported {
                start.check_reported(&scratch.0, work, is_after);
            }
            start.retry(&scratch.0, work, is_after);
        }
    }
    println!("{work:?}: {points} stops, {took_effect} after it took effect, {unreported} of those not reported");
}
#[test]
fn a_publication_is_there_or_not_wherever_the_process_stops() {
    stop_everywhere(Work::Publish);
}
#[test]
fn a_packed_publication_is_there_or_not_wherever_the_process_stops() {
    stop_everywhere(Work::PublishPacked);
}
#[test]
fn a_compaction_loses_nothing_wherever_the_process_stops() {
    stop_everywhere(Work::Compact);
}
#[cfg(feature = "dense")]
#[test]
fn a_dense_compaction_loses_nothing_wherever_the_process_stops() {
    stop_everywhere(Work::CompactDense);
}
#[cfg(feature = "dense")]
#[test]
fn indexes_that_go_and_come_lose_nothing_wherever_the_process_stops() {
    stop_everywhere(Work::Reindex);
}
#[test]
fn a_backup_is_there_or_not_wherever_the_process_stops() {
    stop_everywhere(Work::Backup);
}
#[test]
fn a_saved_session_is_the_old_or_the_new_one_wherever_the_process_stops() {
    stop_everywhere(Work::Save);
}
/// Fail at every call, once and from then on.
fn fail_everywhere(work: Work) {
    let start = Start::new();
    let files = start.files();
    let run = |fault, at, dir: &Path| {
        let mut was_reported = false;
        let (out, names) = calls::with(fault, at, || start.work(work, dir, || was_reported = true));
        // Closing cannot report anything.
        assert_eq!(out.is_ok(), was_reported);
        (out, names)
    };
    let counted = files.copy("counted");
    // SQLite does some things only once in a process.
    run(Fault::None, 0, &counted.0).0.unwrap();
    let (mut refused, mut uncertain, mut calls) = (0, vec![], 0);
    for fault in FAILURES {
        let fresh = files.copy("counted");
        let (_, names) = run(Fault::None, 0, &fresh.0);
        calls = names.len();
        for (at, name) in names.iter().enumerate() {
            let scratch = files.copy("failed");
            let out = run(fault, at, &scratch.0).0;
            let is_after = start.check(&scratch.0, work);
            match out {
                Ok(()) => start.check_reported(&scratch.0, work, is_after),
                Err(_) => {
                    refused += 1;
                    if is_after {
                        uncertain.push(format!("{fault:?} {name}"));
                    }
                }
            }
            start.retry(&scratch.0, work, is_after);
        }
    }
    println!("{work:?}: {calls} calls, {refused} errors, took effect all the same: {uncertain:?}");
    assert!(refused > 0);
    // The commit was written and only its sync failed.
    assert!(uncertain.iter().all(|u| u.ends_with("sync")));
}
#[test]
fn failing_calls_of_a_publication_are_reported_and_lose_nothing() {
    fail_everywhere(Work::Publish);
}
#[test]
fn failing_calls_of_a_packed_publication_are_reported_and_lose_nothing() {
    fail_everywhere(Work::PublishPacked);
}
#[test]
fn failing_calls_of_a_compaction_are_reported_and_lose_nothing() {
    fail_everywhere(Work::Compact);
}
#[cfg(feature = "dense")]
#[test]
fn failing_calls_of_a_dense_compaction_are_reported_and_lose_nothing() {
    fail_everywhere(Work::CompactDense);
}
#[cfg(feature = "dense")]
#[test]
fn failing_calls_while_indexes_go_and_come_are_reported_and_lose_nothing() {
    fail_everywhere(Work::Reindex);
}
#[test]
fn failing_calls_of_a_backup_are_reported_and_lose_nothing() {
    fail_everywhere(Work::Backup);
}
#[test]
fn failing_calls_of_a_save_are_reported_and_lose_nothing() {
    fail_everywhere(Work::Save);
}
/// This shows that the syncs are asked for, not what a device does with them.
#[test]
fn a_pack_is_synced_before_it_gets_its_name_and_before_a_row_names_it() {
    let start = Start::new();
    let files = start.files();
    let works = Work::of_repository().filter(|work| !matches!(work, Work::Publish | Work::Backup));
    for work in works {
        let scratch = files.copy("order");
        let mut repo = Repository::open(&scratch.file(), Durability::Device).unwrap();
        let act = || start.sample.act(&mut repo, work, &scratch.0);
        let (out, mut names) = calls::with(Fault::None, 0, act);
        out.unwrap();
        names.retain(|name| *name != "open");
        // Only packs use this call. SQLite writes its rows with the other.
        const PACK: [&str; 4] = ["write", "full sync", "rename", "full sync"];
        let mut rest = &names[..];
        let (mut packs, mut named) = (0, 0);
        while !rest.is_empty() {
            if rest[0] == PACK[0] {
                assert!(rest.starts_with(&PACK), "{work:?}: {names:?}");
                (packs, rest) = (packs + 1, &rest[PACK.len()..]);
            } else {
                assert_ne!(rest[0], "rename", "{work:?}: {names:?}");
                // The first row comes after a pack.
                assert!(rest[0] != "pwrite" || packs > 0, "{work:?}: {names:?}");
                named += usize::from(rest[0] == "pwrite");
                rest = &rest[1..];
            }
        }
        assert!(packs > 0 && named > 0, "{work:?}: {names:?}");
        let row = names.iter().position(|name| *name == "pwrite").unwrap();
        assert!(names[row..].contains(&"full sync"), "{work:?}: {names:?}");
    }
}
/// The caller keeps the repository open and tries again with it.
#[test]
fn a_repository_goes_on_after_any_failed_call() {
    let start = Start::new();
    let files = start.files();
    for work in Work::of_repository().filter(|work| *work != Work::Backup) {
        for fault in FAILURES {
            for at in 0.. {
                let scratch = files.copy("open");
                let mut repo = Repository::open(&scratch.file(), Durability::Device).unwrap();
                let (out, names) =
                    calls::with(fault, at, || start.sample.act(&mut repo, work, &scratch.0));
                if names.len() <= at {
                    break;
                }
                let seen = heads(&repo);
                match out {
                    Ok(()) if work.shows() => assert_eq!(seen, start.sample.after()),
                    Ok(()) => {}
                    Err(_) => {
                        assert_eq!(seen, start.sample.before(), "{fault:?} {at} {names:?}");
                        start.sample.act(&mut repo, work, &scratch.0).unwrap();
                    }
                }
                drop(repo);
                assert_eq!(start.check(&scratch.0, work), work.shows());
            }
        }
    }
}
/// A repository that cannot be read in full is refused. It is never shorter.
#[test]
fn reading_reports_every_failed_call() {
    let sample = Sample::new();
    let files = sample.left_behind("read");
    let read =
        |file: &Path| Repository::open(file, Durability::Device).and_then(|repo| check_all(&repo));
    let (mut refused, mut read_all) = (0, 0);
    for fault in [Fault::Fail(libc::EACCES), Fault::FailFrom(libc::EMFILE)] {
        for at in 0.. {
            let scratch = files.copy("unread");
            let (out, names) = calls::with(fault, at, || read(&scratch.file()));
            if names.len() <= at {
                break;
            }
            match out {
                Ok(heads) => {
                    assert_eq!(heads, sample.before());
                    read_all += 1;
                }
                Err(_) => refused += 1,
            }
            assert_eq!(complete(&scratch.file()), sample.before());
        }
    }
    println!("{refused} refused, {read_all} read in full");
    assert!(refused > 0);
}
