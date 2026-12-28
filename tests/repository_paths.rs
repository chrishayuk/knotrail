#![cfg(all(feature = "compute", feature = "sqlite", unix))]
//! A repository finds its files however its path was written, and says so when
//! one of them is lost.
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
#[allow(dead_code)]
#[path = "stored/calls.rs"]
mod calls;
#[path = "saved/desk.rs"]
mod desk;
#[allow(dead_code)]
mod saved;
#[path = "saved/scratch.rs"]
mod scratch;
mod stored;

use desk::{stored, Desk};
use knotrail::{
    compute::{tables::Failed, Unopened},
    ordered2::*,
};
use std::{
    env, fs, io,
    os::unix::fs::{symlink, PermissionsExt},
    path::{Path, PathBuf},
    thread,
};
use stored::*;

const WHERE: [&str; 2] = ["graph-wal", "graph-shm"];

fn kind<T>(out: Result<T, Failure>) -> io::ErrorKind {
    match out.err().expect("an error") {
        Failure::Io(e) => e.kind(),
        other => panic!("{other:?}"),
    }
}
fn packs_in(dir: &Path) -> Vec<PathBuf> {
    let files = fs::read_dir(dir).unwrap().map(|e| e.unwrap().path());
    let mut packs: Vec<_> = files
        .filter(|path| path.extension().is_some_and(|e| e == "pack"))
        .collect();
    packs.sort();
    packs
}

// ---- One repository, several paths ----

#[test]
fn a_process_that_changes_its_directory() {
    let Some(told) = told() else { return };
    let sample = Sample::new();
    env::set_current_dir(&told[0]).unwrap();
    let mut repo = quick(Path::new("graph")).unwrap();
    env::set_current_dir(&told[1]).unwrap();
    repo.publish_packed(MAIN, &sample.next, &[]).unwrap();
    let store = repo.load(Verify::Now).unwrap();
    repo.compact(&store, &[], LIMIT).unwrap();
    assert_eq!(check_all(&repo).unwrap(), sample.after());
    let left = repo.unreferenced().unwrap();
    assert_eq!(left.len(), 2, "{left:?}");
}
#[test]
fn packs_stay_beside_the_database_after_a_change_of_directory() {
    let sample = Sample::new();
    let scratch = sample.left_behind("directory");
    let elsewhere = Scratch::new("elsewhere");
    let tell = [&scratch.0, &elsewhere.0].map(|dir| dir.to_str().unwrap());
    let out = again("a_process_that_changes_its_directory", &tell).output();
    assert!(out.as_ref().unwrap().status.success(), "{out:?}");
    assert_eq!(fs::read_dir(&elsewhere.0).unwrap().count(), 0);
    assert_eq!(complete(&scratch.file()), sample.after());
}
/// Links to the database: beside it, elsewhere, and through another link.
fn links(scratch: &Scratch, elsewhere: &Scratch) -> [PathBuf; 3] {
    let beside = scratch.0.join("beside");
    let away = elsewhere.0.join("away");
    let twice = elsewhere.0.join("twice");
    symlink("graph", &beside).unwrap();
    symlink(scratch.file(), &away).unwrap();
    symlink("away", &twice).unwrap();
    [beside, away, twice]
}
#[test]
fn a_link_and_its_database_are_one_repository() {
    let sample = Sample::new();
    for n in 0..3 {
        let (scratch, elsewhere) = (Scratch::new("linked"), Scratch::new("links"));
        let link = &links(&scratch, &elsewhere)[n];
        // Nothing is there yet, so this makes what the link leads to.
        let mut repo = Repository::create(link, Durability::System).unwrap();
        assert!(fs::symlink_metadata(link).unwrap().is_symlink());
        repo.publish_packed(MAIN, &sample.first, &[]).unwrap();
        let named = repo.packs().unwrap();
        let direct = quick(&scratch.file()).unwrap();
        assert_eq!(direct.packs().unwrap()[0].pin, named[0].pin);
        assert_eq!(check_all(&direct).unwrap(), heads(&repo));
        let store = repo.load(Verify::Now).unwrap();
        repo.compact(&store, &[], LIMIT).unwrap();
        assert_eq!(check_all(&direct).unwrap(), heads(&repo));
        let looked = Repository::look(link, |repo| Ok(check_all(repo).unwrap()));
        assert_eq!(looked.unwrap(), heads(&repo));
        assert!(packs_in(&elsewhere.0).is_empty());
        let copy = repo.backup(&elsewhere.0.join("copy")).unwrap();
        assert_eq!(check_all(&copy).unwrap(), heads(&repo));
    }
}
#[test]
fn a_backup_through_a_link_goes_where_the_link_leads() {
    let sample = Sample::new();
    let scratch = Scratch::new("to-link");
    let repo = sample.publish(&scratch.file());
    let (link, to) = (scratch.0.join("link"), scratch.0.join("copy"));
    symlink("copy", &link).unwrap();
    drop(repo.backup(&link).unwrap());
    assert_eq!(complete(&to), sample.before());
    assert_eq!(complete(&link), sample.before());
    assert_eq!(kind(repo.backup(&link)), io::ErrorKind::AlreadyExists);
}
// ---- Lost logs ----

/// Take the files of the log away from everybody who has them open.
fn lose(path: &Path, is_replaced: bool) {
    let whole = fs::read(path).unwrap();
    fs::remove_file(path).unwrap();
    if is_replaced {
        fs::write(path, whole).unwrap();
    }
}
type Write = fn(&Sample, &mut Repository) -> Result<(), Failure>;
const WRITES: [(&str, Write); 6] = [
    ("publish", |s, r| r.publish(MAIN, &s.next, &[]).map(drop)),
    ("publish_packed", |s, r| {
        r.publish_packed(MAIN, &s.next, &[]).map(drop)
    }),
    ("compact", |s, r| r.compact(&s.store, &[], LIMIT).map(drop)),
    ("branch", |_, r| r.branch("new", MAIN).map(drop)),
    ("branch_at", |s, r| {
        let store = r.load(Verify::Now)?;
        r.branch_at("new", s.first.pin(), &store).map(drop)
    }),
    ("add_notes", |_, r| {
        let (kind, data) = ("why".into(), vec![1]);
        r.add_notes(&[Note { kind, data }])
    }),
];
#[test]
fn a_write_into_a_lost_log_is_no_success() {
    let sample = Sample::new();
    for file in WHERE {
        for is_replaced in [false, true] {
            for (name, write) in WRITES {
                let scratch = sample.left_behind("lost-log");
                let mut repo = quick(&scratch.file()).unwrap();
                lose(&scratch.0.join(file), is_replaced);
                let refused = write(&sample, &mut repo);
                let refused = refused.expect_err(&format!("{file} {is_replaced} {name}"));
                assert_eq!(kind::<()>(Err(refused)), io::ErrorKind::NotFound);
                // Nothing was written, since others may be using a new log.
                assert_eq!(heads(&repo), sample.before());
            }
        }
    }
}
#[test]
fn a_save_into_a_lost_log_is_no_success() {
    for name in WHERE {
        for is_replaced in [false, true] {
            let mut desk = Desk::new();
            let sessions = desk.sessions(desk::ROOMY);
            let mut session = saved::observed(&desk.graph(), 1..=2);
            sessions
                .save(&mut desk.repo, desk::NAME, &mut session)
                .unwrap();
            session.observe(&desk.graph(), [(1, 3)]).unwrap();
            lose(&desk.scratch.0.join(name), is_replaced);
            let refused = sessions.save(&mut desk.repo, desk::NAME, &mut session);
            assert_eq!(kind(stored(refused)), io::ErrorKind::NotFound, "{name}");
            // Nor does this one go on reading what nobody else can find.
            let opened = sessions.open(
                &desk.repo,
                desk::NAME,
                saved::Sums,
                &desk.store,
                saved::LIMITS,
            );
            let Err(Unopened::Saved(Failed::Store(failure))) = opened else {
                panic!("{name} is lost and was read");
            };
            assert_eq!(kind::<()>(Err(failure)), io::ErrorKind::NotFound, "{name}");
            // Whoever opens the repository anew finds what was acknowledged.
            if is_replaced {
                desk.repo = quick(&desk.scratch.0.join("graph")).unwrap();
                let sessions = desk.sessions(desk::ROOMY);
                assert_eq!(desk.open(&sessions, saved::LIMITS).ticks(), 2, "{name}");
            }
        }
    }
}
/// The file is there when the write begins, and is removed on the way.
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
#[test]
fn a_file_lost_during_a_write_is_noticed() {
    let sample = Sample::new();
    for name in ["graph", "graph-wal", "graph-shm"] {
        for (what, write) in WRITES {
            let run = |fault, at| {
                let scratch = sample.left_behind("on-the-way");
                let mut repo = quick(&scratch.file()).unwrap();
                let path = scratch.0.join(name).to_str().unwrap().to_string();
                let fault = match fault {
                    true => calls::Fault::Lose(path.leak()),
                    false => calls::Fault::None,
                };
                calls::with(fault, at, || write(&sample, &mut repo))
            };
            let (out, calls) = run(false, 0);
            out.unwrap();
            assert!(!calls.is_empty());
            for at in 0..calls.len() {
                let (out, _) = run(true, at);
                assert!(out.is_err(), "{name} {what} {at} of {calls:?}");
            }
        }
    }
}
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
#[test]
fn a_file_lost_during_a_save_is_noticed() {
    for name in ["graph", "graph-wal", "graph-shm"] {
        let run = |is_lost, at| {
            let mut desk = Desk::new();
            let sessions = desk.sessions(desk::ROOMY);
            let mut session = saved::observed(&desk.graph(), 1..=2);
            let path = desk.scratch.0.join(name).to_str().unwrap().to_string();
            let fault = match is_lost {
                true => calls::Fault::Lose(path.leak()),
                false => calls::Fault::None,
            };
            calls::with(fault, at, || {
                sessions.save(&mut desk.repo, desk::NAME, &mut session)
            })
        };
        let (out, calls) = run(false, 0);
        out.unwrap();
        assert!(!calls.is_empty());
        for at in 0..calls.len() {
            assert!(run(true, at).0.is_err(), "{name} {at} of {calls:?}");
        }
    }
}
/// Whoever leaves last removes the log, while others are just arriving.
#[test]
fn coming_and_going_is_no_loss() {
    let sample = Sample::new();
    let scratch = Scratch::new("coming");
    drop(sample.publish(&scratch.file()));
    let (users, rounds) = (6, amount(30, 1000));
    thread::scope(|scope| {
        for user in 0..users {
            let file = scratch.file();
            scope.spawn(move || {
                for round in 0..rounds {
                    let mut repo = quick(&file).unwrap();
                    repo.branch(&format!("{user}-{round}"), MAIN).unwrap();
                }
            });
        }
    });
    let expected = users * rounds + sample.before().len() as u64;
    assert_eq!(
        heads(&quick(&scratch.file()).unwrap()).len() as u64,
        expected
    );
}
/// What others do every day changes neither the file of the log nor its name.
#[test]
fn checkpoints_and_other_users_are_no_loss() {
    let sample = Sample::new();
    let scratch = Scratch::new("daily");
    let mut repo = Repository::create(&scratch.file(), Durability::System).unwrap();
    repo.publish(MAIN, &sample.first, &[]).unwrap();
    let mut other = quick(&scratch.file()).unwrap();
    for n in 0..60 {
        let name = format!("branch{n}");
        match n % 6 {
            0 => {
                let db = rusqlite::Connection::open(scratch.file()).unwrap();
                let checkpoint = "PRAGMA wal_checkpoint(TRUNCATE)";
                db.query_row(checkpoint, [], |_| Ok(())).unwrap();
            }
            1 => drop(quick(&scratch.file()).unwrap()),
            2 => _ = Repository::look(&scratch.file(), |repo| repo.head(MAIN)).unwrap(),
            3 => {
                let store = repo.load(Verify::Now).unwrap();
                other.compact(&store, &[], LIMIT).unwrap();
            }
            4 => {
                // The last one to leave removes the log. The next makes another.
                drop((repo, other));
                assert!(WHERE.iter().all(|file| !scratch.0.join(file).exists()));
                repo = quick(&scratch.file()).unwrap();
                other = quick(&scratch.file()).unwrap();
            }
            _ => drop(repo.backup(&scratch.0.join(&name)).unwrap()),
        }
        repo.branch(&name, MAIN).unwrap();
        other.branch(&format!("{name}-other"), MAIN).unwrap();
    }
    assert_eq!(complete(&scratch.file()).len(), 121);
}

// ---- Directories ----

/// A directory whose files can be used but not listed.
#[test]
fn a_directory_that_cannot_be_listed_will_do() {
    let sample = Sample::new();
    let scratch = Scratch::new("unlisted");
    let set = |mode| fs::set_permissions(&scratch.0, PermissionsExt::from_mode(mode)).unwrap();
    set(0o300);
    let missing = quick(&scratch.file()).map(drop);
    let created = Repository::create(&scratch.file(), Durability::System)
        .and_then(|mut repo| repo.publish(MAIN, &sample.first, &[]));
    let read = quick(&scratch.file()).and_then(|repo| check_all(&repo));
    set(0o700);
    assert_eq!(kind(missing), io::ErrorKind::NotFound);
    assert_eq!(read.unwrap()[MAIN], created.unwrap());
}
/// Some file systems take both spellings for one name, and others do not.
#[test]
fn a_lost_database_is_noticed_under_another_spelling() {
    let sample = Sample::new();
    let scratch = Scratch::new("spelling");
    drop(sample.publish(&scratch.file()));
    fs::remove_file(scratch.file()).unwrap();
    let is_same = scratch.0.join("GRAPH-probe");
    fs::write(scratch.0.join("graph-probe"), "").unwrap();
    let is_same = is_same.exists();
    let other = Repository::create(&scratch.0.join("GRAPH"), Durability::System);
    match is_same {
        true => assert_eq!(kind(other), io::ErrorKind::AlreadyExists),
        false => drop(other.unwrap()),
    }
}
