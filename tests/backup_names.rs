#![cfg(all(feature = "ordered2", feature = "sqlite"))]
//! Several that want one name for a backup or a new repository. One gets it, and
//! everybody else is told.
#[cfg(target_os = "macos")]
#[path = "stored/disk.rs"]
#[allow(dead_code)]
mod disk;
mod stored;

use knotrail::ordered2::*;
use std::{
    fs, io,
    path::Path,
    sync::Barrier,
    thread,
    time::{Duration, Instant},
};
use stored::*;

const THEIRS: &str = "theirs";
const DONE: &str = "done";
const TAKEN: &str = "taken";
const PATIENCE: Duration = Duration::from_secs(30);

/// Two repositories that differ, each with a pack. Returns their names and heads.
fn sources(sample: &Sample, scratch: &Scratch) -> [(&'static str, Heads); 2] {
    let [_, mut other] = NAMES.map(|name| sample.publish(&scratch.0.join(name)));
    other.publish_packed(MAIN, &sample.next, &[]).unwrap();
    [(NAMES[0], sample.before()), (NAMES[1], sample.after())]
}
const NAMES: [&str; 2] = ["one", "other"];

fn is_taken<T>(out: &Result<T, Failure>) -> bool {
    matches!(out, Err(Failure::Io(e)) if e.kind() == io::ErrorKind::AlreadyExists)
}
/// Make a backup and use it at once, while others may still be at work.
fn back_up(from: &Path, to: &Path) -> Result<Heads, Failure> {
    let mut copy = quick(from)?.backup(to)?;
    let (kind, data) = ("test".into(), b"mine".to_vec());
    copy.add_notes(&[Note { kind, data }])?;
    check_all(&copy)
}
/// The name holds this, and nothing is left over but packs.
fn holds(file: &Path, heads: &Heads) {
    assert_eq!(complete(file), *heads);
    let left = quick(file).unwrap().unreferenced().unwrap();
    let is_pack = |path: &Path| path.extension().is_some_and(|e| e == "pack");
    assert!(left.iter().all(|path| is_pack(path)), "{left:?}");
}
#[test]
fn one_of_two_backups_gets_the_name() {
    let sample = Sample::new();
    let scratch = Scratch::new("two-backups");
    let sources = sources(&sample, &scratch);
    for round in 0..amount(30, 500) {
        let to = scratch.0.join(format!("copy{round}"));
        let start = Barrier::new(2);
        let outs = thread::scope(|scope| {
            let running = NAMES.map(|name| {
                let (from, to, start) = (scratch.0.join(name), &to, &start);
                scope.spawn(move || {
                    start.wait();
                    back_up(&from, to)
                })
            });
            running.map(|one| one.join().unwrap())
        });
        let winner = outs.iter().position(Result::is_ok).unwrap();
        assert!(is_taken(&outs[1 - winner]), "{outs:?}");
        assert_eq!(*outs[winner].as_ref().unwrap(), sources[winner].1);
        holds(&to, &sources[winner].1);
    }
}
#[test]
fn a_process_that_wants_a_name() {
    let Some(told) = told() else { return };
    let [from, go, to] = [0, 1, 2].map(|n| Path::new(&told[n]));
    let start = Instant::now();
    while !go.exists() {
        assert!(start.elapsed() < PATIENCE);
        thread::yield_now();
    }
    match back_up(from, to) {
        Ok(_) => println!("{DONE}"),
        out if is_taken(&out) => println!("{TAKEN}"),
        out => panic!("{out:?}"),
    }
}
#[test]
fn one_of_two_processes_gets_the_name() {
    let sample = Sample::new();
    let scratch = Scratch::new("two-processes");
    let sources = sources(&sample, &scratch);
    for round in 0..amount(15, 200) {
        let to = scratch.0.join(format!("copy{round}"));
        let go = scratch.0.join(format!("go{round}"));
        let running = NAMES.map(|name| {
            let from = scratch.0.join(name);
            let tell = [&from, &go, &to].map(|path| path.to_str().unwrap());
            again("a_process_that_wants_a_name", &tell).spawn().unwrap()
        });
        thread::sleep(Duration::from_millis(50));
        fs::write(go, "").unwrap();
        let said = running.map(|one| {
            let out = one.wait_with_output().unwrap();
            assert!(out.status.success(), "{out:?}");
            String::from_utf8(out.stdout).unwrap()
        });
        let winner = said.iter().position(|said| said.contains(DONE)).unwrap();
        assert!(said[1 - winner].contains(TAKEN), "{said:?}");
        holds(&to, &sources[winner].1);
    }
}
/// Somebody creates a repository under the name while the backup is made.
#[test]
fn a_new_repository_and_a_backup_do_not_share_a_name() {
    let sample = Sample::new();
    let scratch = Scratch::new("created");
    drop(sample.publish(&scratch.file()));
    let (mut created, mut backed_up) = (0, 0);
    for round in 0..amount(40, 500) {
        let to = scratch.0.join(format!("copy{round}"));
        let is_begun = || {
            let names = fs::read_dir(&scratch.0).unwrap();
            let begin = format!("copy{round}.");
            names.into_iter().any(|name| {
                let name = name.unwrap().file_name();
                name.to_str().unwrap().starts_with(&begin)
            })
        };
        let (copied, theirs) = thread::scope(|scope| {
            let copy = scope.spawn(|| back_up(&scratch.file(), &to));
            // As soon as the first unfinished file is there, or some time later.
            while !is_begun() && !copy.is_finished() {
                thread::yield_now();
            }
            thread::sleep(Duration::from_micros(round % 8 * 2000));
            let theirs = Repository::create(&to, Durability::System)
                .and_then(|mut repo| repo.publish(THEIRS, &sample.first, &[]));
            (copy.join().unwrap(), theirs)
        });
        match (copied, theirs) {
            (Ok(heads), refused) => {
                assert!(is_taken(&refused), "{refused:?}");
                assert_eq!(heads, sample.before());
                holds(&to, &heads);
                backed_up += 1;
            }
            (refused, Ok(tip)) => {
                assert!(is_taken(&refused), "{refused:?}");
                holds(&to, &[(THEIRS.into(), tip)].into());
                created += 1;
            }
            (one, other) => panic!("nobody got it: {one:?} {other:?}"),
        }
    }
    println!("{backed_up} backups, {created} new repositories");
}
/// Without hard links no name can be taken safely, so none is.
#[cfg(target_os = "macos")]
#[test]
fn a_file_system_without_hard_links_gets_no_backup() {
    let disk = disk::Disk::of("ExFAT");
    let sample = Sample::new();
    let mut repo = sample.publish(&disk.path().join("graph"));
    // The log is emptied and written again. That is no loss.
    for n in 0..6 {
        let db = rusqlite::Connection::open(disk.path().join("graph")).unwrap();
        let checkpoint = "PRAGMA wal_checkpoint(TRUNCATE)";
        db.query_row(checkpoint, [], |_| Ok(())).unwrap();
        let (kind, data) = ("test".into(), vec![n]);
        repo.add_notes(&[Note { kind, data }]).unwrap();
    }
    let to = disk.path().join("copy");
    let refused = repo.backup(&to).unwrap_err();
    assert!(refused.to_string().contains("hard link"), "{refused}");
    assert!(matches!(refused, Failure::Io(e) if e.kind() == io::ErrorKind::Unsupported));
    let left = fs::read_dir(disk.path()).unwrap();
    let left = left.map(|e| e.unwrap().file_name().into_string().unwrap());
    let left: Vec<_> = left.filter(|name| name.starts_with("copy")).collect();
    assert!(left.is_empty(), "{left:?}");
    assert_eq!(check_all(&repo).unwrap(), sample.before());
}
#[test]
fn a_backup_into_a_folder_that_is_not_there_names_it() {
    let sample = Sample::new();
    let scratch = Scratch::new("no-folder");
    let from = scratch.0.join(NAMES[0]);
    sample.publish(&from);
    let folder = scratch.0.join("not-made");
    let refused = quick(&from).unwrap().backup(&folder.join("copy"));
    let Err(Failure::Io(e)) = refused else {
        panic!("not refused as it should be: {refused:?}")
    };
    assert_eq!(e.kind(), io::ErrorKind::NotFound);
    assert!(e.to_string().contains(&folder.display().to_string()), "{e}");
    assert!(!folder.exists());
    fs::create_dir(&folder).unwrap();
    back_up(&from, &folder.join("copy")).unwrap();
}
