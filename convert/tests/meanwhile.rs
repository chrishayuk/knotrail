#![cfg(unix)]
//! What others do to the files while the converter works.
mod older;

use older::*;
use rusqlite::{Connection, OpenFlags};
use std::{
    fs,
    process::Stdio,
    sync::atomic::{AtomicBool, Ordering},
    thread,
    time::{Duration, SystemTime},
};

/// A program that changes one of these files all the time. Most of what the
/// converter does falls between two changes, so it has to run a few times.
#[test]
fn somebody_who_is_writing_is_noticed() {
    let home = Home::both("writing");
    let is_done = AtomicBool::new(false);
    for name in ["old", "old-wal"] {
        is_done.store(false, Ordering::Relaxed);
        thread::scope(|scope| {
            scope.spawn(|| {
                let file = fs::File::options().write(true).open(home.path(name));
                let (file, mut n) = (file.unwrap(), 0);
                while !is_done.load(Ordering::Relaxed) {
                    n += 1;
                    let time = SystemTime::UNIX_EPOCH + Duration::from_secs(n % 1_000_000);
                    file.set_modified(time).unwrap();
                }
            });
            let is_noticed = (0..200).any(|_| {
                let out = home.run(&["--repository", "ln", "new"]);
                let _ = fs::remove_file(home.path("new"));
                String::from_utf8_lossy(&out.stderr).contains("somebody is writing")
            });
            is_done.store(true, Ordering::Relaxed);
            assert!(is_noticed, "{name}");
        });
    }
}
/// The new name is free at first, and somebody takes it while the converter works.
#[test]
fn a_file_that_appears_meanwhile_is_kept() {
    let home = Home::both("meanwhile");
    for part in ["--repository", "--journal"] {
        let is_begun = || {
            let names = fs::read_dir(&home.0).unwrap();
            let mut names = names.map(|name| name.unwrap().file_name().into_string().unwrap());
            names.any(|name| name.starts_with("new.") && name.contains(".partial"))
        };
        let mut is_tried = false;
        for _ in 0..100 {
            let mut child = home.command(&[part, "ln", "new"]);
            let mut child = child.stderr(Stdio::piped()).spawn().unwrap();
            while !is_begun() && child.try_wait().unwrap().is_none() {}
            // Only if the converter does not have the name yet.
            let taken = fs::File::create_new(home.path("new"));
            let out = child.wait_with_output().unwrap();
            let said = String::from_utf8_lossy(&out.stderr);
            if taken.is_ok() {
                assert_eq!(fs::read(home.path("new")).unwrap(), b"", "{part}");
                let is_told = ["is something already", "must not exist yet"];
                assert!(is_told.iter().any(|told| said.contains(told)), "{said}");
                is_tried = true;
            }
            fs::remove_file(home.path("new")).unwrap();
            if is_tried {
                break;
            }
        }
        assert!(is_tried, "{part}");
    }
}

/// A log that SQLite cannot move into the file yet still holds the commits, and
/// the file alone would be a repository without them.
#[test]
fn a_new_repository_with_a_log_left_gets_no_name() {
    let home = Home::both("log-left");
    let mut is_refused = false;
    for _ in 0..100 {
        let mut child = home.command(&["--journal", "ln", "new"]);
        let mut child = child.stderr(Stdio::piped()).spawn().unwrap();
        let partial = home.path(format!("new.partial-{}", child.id()));
        let log = home.path(format!("new.partial-{}-wal", child.id()));
        while !log.exists() && child.try_wait().unwrap().is_none() {}
        // Reading keeps the log where it is until this is closed.
        let reader = Connection::open_with_flags(partial, OpenFlags::SQLITE_OPEN_READ_WRITE);
        let is_reading = reader.as_ref().is_ok_and(|db| {
            let sql = "BEGIN; SELECT count(*) FROM sqlite_schema;";
            db.execute_batch(sql).is_ok()
        });
        let out = child.wait_with_output().unwrap();
        drop(reader);
        let said = String::from_utf8_lossy(&out.stderr);
        if home.path("new").exists() {
            assert_eq!(heads(&home.path("new"))[0].2, 2, "{is_reading}");
            fs::remove_file(home.path("new")).unwrap();
        } else if said.contains("could not be completed") {
            is_refused = true;
            break;
        }
    }
    assert!(is_refused);
}
