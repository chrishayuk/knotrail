#![cfg(all(feature = "ordered2", feature = "sqlite", feature = "snapshot"))]
//! Reading a repository leaves no trace, whoever else has it open, and shows
//! what was published.
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
#[path = "stored/calls.rs"]
#[allow(dead_code)]
mod calls;
#[cfg(target_os = "macos")]
#[path = "stored/disk.rs"]
#[allow(dead_code)]
mod disk;
mod stored;

use knotrail::{
    journal::{self, Journal},
    ordered2::*,
    pin,
    snapshot::{encode, Node},
    Error, Pin,
};
use rusqlite::{ffi, Connection};
use std::{
    collections::BTreeMap,
    fs, io,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};
use stored::*;

/// A refusal comes long before SQLite would give up, which takes 21 seconds.
const AT_ONCE: Duration = Duration::from_secs(5);
const LOG_HEADER: usize = 32;

type Content = BTreeMap<PathBuf, Vec<u8>>;

fn content(dir: &Path) -> Content {
    let paths = fs::read_dir(dir).unwrap().map(|e| e.unwrap().path());
    paths
        .map(|path| (path.clone(), fs::read(path).unwrap()))
        .collect()
}
fn beside(file: &Path, suffix: &str) -> PathBuf {
    file.with_file_name(format!("graph{suffix}"))
}
fn log_len(file: &Path) -> Option<u64> {
    let mut log = file.as_os_str().to_os_string();
    log.push("-wal");
    Some(fs::metadata(log).ok()?.len())
}
fn is_a(failure: &Failure, kind: io::ErrorKind) -> bool {
    matches!(failure, Failure::Io(e) if e.kind() == kind)
}
/// Everything that is there, verified.
fn look(file: &Path) -> Result<Heads, Failure> {
    Repository::look(file, check_all)
}
/// Look, and see that no file has changed.
fn look_at(dir: &Path) -> Result<Heads, Failure> {
    let (before, start) = (content(dir), Instant::now());
    let found = look(&dir.join("graph"));
    assert!(start.elapsed() < AT_ONCE, "{:?}", start.elapsed());
    assert!(content(dir) == before, "a trace");
    found
}
fn checkpoint(file: &Path, how: &str) {
    let database = Connection::open(file).unwrap();
    let run = format!("PRAGMA wal_checkpoint({how})");
    database.query_row(&run, [], |_| Ok(())).unwrap();
}
fn failed(code: i32) -> Failure {
    rusqlite::Error::SqliteFailure(ffi::Error::new(code), None).into()
}

#[test]
fn reading_changes_nothing_when_closed_and_after_a_stop() {
    let sample = Sample::new();
    let dir = Scratch::new("look");
    let repository = sample.publish(&dir.file());
    // With the index of the log, as a killed process leaves it.
    let killed = Scratch::new("look-killed");
    for (path, bytes) in content(&dir.0) {
        fs::write(killed.0.join(path.file_name().unwrap()), bytes).unwrap();
    }
    assert!(log_len(&killed.file()).unwrap() > LOG_HEADER as u64);
    assert_eq!(look_at(&killed.0).unwrap(), sample.before());
    drop(repository);
    assert_eq!(log_len(&dir.file()), None);
    assert_eq!(look_at(&dir.0).unwrap(), sample.before());
    // The closure can run twice, and a second copy would be refused.
    let copy = Scratch::new("look-copy");
    let refused = Repository::look(&dir.file(), |repository| repository.backup(&copy.file()));
    assert!(matches!(refused, Err(Failure::Graph(Error::Unsupported))));
    assert!(content(&copy.0).is_empty());
}
#[test]
fn nothing_else_is_opened_and_nothing_is_created() {
    let dir = Scratch::new("look-other");
    let missing = look(&dir.file()).unwrap_err();
    assert!(missing.to_string().contains(dir.file().to_str().unwrap()));
    assert!(is_missing(&missing));
    assert!(Journal::read_only(&dir.file(), LIMIT).is_err());
    assert!(content(&dir.0).is_empty());
    drop(Journal::open(&dir.file(), LIMIT).unwrap());
    assert!(is_a(
        &look_at(&dir.0).unwrap_err(),
        io::ErrorKind::Unsupported
    ));
}
/// Without packs, which are looked for beside the name that was given.
#[test]
fn a_link_leads_to_the_log_beside_the_real_file() {
    let sample = Sample::new();
    let (real, links) = (Scratch::new("look-real"), Scratch::new("look-links"));
    let mut repository = Repository::create(&real.file(), Durability::System).unwrap();
    checkpoint(&real.file(), "TRUNCATE");
    let tip = repository.publish(MAIN, &sample.first, &[]).unwrap();
    let link = links.0.join("link");
    #[cfg(unix)]
    std::os::unix::fs::symlink(real.file(), &link).unwrap();
    #[cfg(windows)]
    std::os::windows::fs::symlink_file(real.file(), &link).unwrap();
    let names = |dir: &Path| content(dir).into_keys().collect::<Vec<_>>();
    let before = (names(&real.0), names(&links.0));
    assert_eq!(look(&link).unwrap(), Heads::from([(MAIN.into(), tip)]));
    assert_eq!((names(&real.0), names(&links.0)), before);
}

/// The log is empty until the first publication, so the file is read alone.
#[test]
fn a_publication_meanwhile_is_not_missed() {
    let sample = Sample::new();
    let dir = Scratch::new("look-meanwhile");
    drop(sample.publish(&dir.file()));
    let mut writer = quick(&dir.file()).unwrap();
    assert_eq!(log_len(&dir.file()), Some(0));
    assert_eq!(look_at(&dir.0).unwrap(), sample.before());
    let mut runs = 0;
    let found = Repository::look(&dir.file(), |repository| {
        runs += 1;
        let found = check_all(repository)?;
        if runs == 1 {
            writer.publish(MAIN, &sample.next, &[])?;
        }
        Ok(found)
    });
    assert_eq!((found.unwrap(), runs), (sample.after(), 2));

    let store = writer.load(Verify::Now).unwrap();
    // Now there is a log, and SQLite keeps reader and writer apart.
    let mut runs = 0;
    let found = Repository::look(&dir.file(), |repository| {
        runs += 1;
        let found = heads(repository);
        writer.branch(&format!("later {runs}"), MAIN)?;
        writer.compact(&store, &[], LIMIT)?;
        // Still the same moment, whatever is read first.
        assert_eq!(check_all(repository)?, found);
        Ok(found)
    });
    assert_eq!((found.unwrap(), runs), (sample.after(), 1));
    assert_eq!(look(&dir.file()).unwrap().len(), 3);
}
/// A compaction shows its commit to readers a moment after it wrote the log. A
/// look that begins in between reads what was before, and then the pack goes.
/// Length and time of the files are the same all the while.
#[test]
fn a_pack_that_goes_meanwhile_is_not_taken_for_lost() {
    let sample = Sample::new();
    let dir = Scratch::new("look-pack");
    let mut writer = sample.publish(&dir.file());
    let store = writer.load(Verify::Now).unwrap();
    let pack = writer.compact(&store, &[], LIMIT).unwrap().path;
    let away = dir.0.join("away");
    let look = |is_lost: bool| {
        let mut runs = 0;
        let found = Repository::look(&dir.file(), |repository| {
            runs += 1;
            if runs > 1 && !is_lost {
                return check_all(repository);
            }
            fs::rename(&pack, &away)?;
            let found = check_all(repository);
            fs::rename(&away, &pack)?;
            found
        });
        (found, runs)
    };
    let (found, runs) = look(false);
    assert_eq!((found.unwrap(), runs), (sample.before(), 2));
    // One that stays away is reported soon.
    let (found, runs) = look(true);
    assert!(is_missing(&found.unwrap_err()));
    assert_eq!(runs, 3);
}
/// Somebody opens the repository, adds a branch and closes it while the closure
/// runs. That leaves no log and a file of the same length. Returns what was
/// found and how often the closure ran.
fn look_beside_a_branch(file: &Path, after: impl Fn()) -> (Heads, usize) {
    let mut runs = 0;
    let found = Repository::look(file, |repository| {
        runs += 1;
        let before = fs::metadata(file)?.len();
        repository.load(Verify::Now)?;
        if runs == 1 {
            quick(file)?.branch("later", MAIN)?;
            after();
        }
        assert_eq!((log_len(file), fs::metadata(file)?.len()), (None, before));
        // What was read before and after need not fit together.
        Ok(repository.branches()?.into_iter().collect())
    });
    (found.unwrap(), runs)
}
/// FAT and exFAT keep no time of change, and there it does.
#[cfg(unix)]
#[test]
fn a_time_that_is_set_back_hides_nothing() {
    let sample = Sample::new();
    let dir = Scratch::new("look-set-back");
    drop(sample.publish(&dir.file()));
    let time = fs::metadata(dir.file()).unwrap().modified().unwrap();
    let (found, runs) = look_beside_a_branch(&dir.file(), || {
        let file = fs::File::options().write(true).open(dir.file()).unwrap();
        file.set_modified(time).unwrap();
    });
    assert_eq!((found.contains_key("later"), runs), (true, 2));
}
/// FAT keeps times in steps of two seconds.
#[cfg(target_os = "macos")]
#[test]
fn a_file_system_with_coarse_times_hides_nothing() {
    let sample = Sample::new();
    let disk = disk::Disk::of("MS-DOS FAT12");
    for round in 0..3 {
        let file = disk.path().join(format!("graph{round}"));
        drop(sample.publish(&file));
        let (found, runs) = look_beside_a_branch(&file, || ());
        assert_eq!((found.contains_key("later"), runs), (true, 2));
    }
}
#[test]
fn a_file_that_keeps_changing_is_given_up() {
    let sample = Sample::new();
    let dir = Scratch::new("look-changing");
    let mut writer = sample.publish(&dir.file());
    checkpoint(&dir.file(), "TRUNCATE");
    let mut runs = 0;
    let found = Repository::look(&dir.file(), |_| {
        runs += 1;
        writer.branch(&format!("later {runs}"), MAIN)?;
        checkpoint(&dir.file(), "TRUNCATE");
        Ok(())
    });
    let refused = found.unwrap_err();
    assert!(is_a(&refused, io::ErrorKind::ResourceBusy), "{refused}");
    assert!(refused.to_string().contains("keeps changing"));
    assert!(runs > 1 && runs < 100);
}
/// SQLite locks a file without a log while it is read, so nothing is repeated.
#[test]
fn a_file_without_a_log_is_read_under_locks() {
    let sample = Sample::new();
    let dir = Scratch::new("look-locks");
    drop(sample.publish(&dir.file()));
    let other = Connection::open(dir.file()).unwrap();
    let mode = "PRAGMA journal_mode=DELETE";
    other.query_row(mode, [], |_| Ok(())).unwrap();
    assert_eq!(look_at(&dir.0).unwrap(), sample.before());
    other.busy_timeout(Duration::ZERO).unwrap();
    let mut runs = 0;
    let found = Repository::look(&dir.file(), |repository| {
        runs += 1;
        let write = other.execute_batch("PRAGMA user_version=1");
        assert!(write.unwrap_err().to_string().contains("locked"));
        Ok(heads(repository))
    });
    assert_eq!((found.unwrap(), runs), (sample.before(), 1));
}
#[test]
fn an_error_of_a_moment_is_not_the_answer() {
    let sample = Sample::new();
    let dir = Scratch::new("look-moment");
    let _writer = sample.publish(&dir.file());
    let run = |code| {
        let mut runs = 0;
        let found = Repository::look(&dir.file(), |repository| {
            runs += 1;
            match runs {
                1 => Err(failed(code)),
                _ => Ok(heads(repository)),
            }
        });
        (found, runs)
    };
    for code in [
        ffi::SQLITE_READONLY,
        ffi::SQLITE_CANTOPEN,
        ffi::SQLITE_READONLY_ROLLBACK,
    ] {
        let (found, runs) = run(code);
        assert_eq!((found.unwrap(), runs), (sample.before(), 2));
    }
    let (refused, runs) = run(ffi::SQLITE_FULL);
    assert!(matches!(refused, Err(Failure::Database(_))));
    assert_eq!(runs, 1);
}

/// What the documentation of `look` and `open` warns of. If this fails, SQLite
/// has changed and the warning can go.
#[test]
fn a_writer_opened_while_looking_has_to_be_opened_again() {
    let sample = Sample::new();
    let dir = Scratch::new("look-first");
    for (path, bytes) in {
        let live = Scratch::new("look-first-live");
        let _writer = sample.publish(&live.file());
        content(&live.0)
    } {
        fs::write(dir.0.join(path.file_name().unwrap()), bytes).unwrap();
    }
    let publish = |writer: &mut Repository| writer.publish(MAIN, &sample.next, &[]);
    let mut writer = Repository::look(&dir.file(), |repository| {
        assert_eq!(heads(repository), sample.before());
        let mut writer = quick(&dir.file())?;
        assert!(publish(&mut writer).is_err());
        Ok(writer)
    })
    .unwrap();
    assert!(publish(&mut writer).is_err());
    drop(writer);
    publish(&mut quick(&dir.file()).unwrap()).unwrap();
    assert_eq!(look(&dir.file()).unwrap(), sample.after());
}

#[test]
fn a_log_without_content_is_none_and_one_without_index_is_refused_at_once() {
    let sample = Sample::new();
    let closed = Scratch::new("look-header");
    drop(sample.publish(&closed.file()));
    let left = sample.left_behind("look-index");
    let log = fs::read(beside(&left.file(), "-wal")).unwrap();
    for len in [0, 5, LOG_HEADER] {
        fs::write(beside(&closed.file(), "-wal"), &log[..len]).unwrap();
        fs::write(beside(&closed.file(), "-shm"), vec![0; 1 << 15]).unwrap();
        assert_eq!(look_at(&closed.0).unwrap(), sample.before(), "{len}");
    }
    let refused = look_at(&left.0).unwrap_err();
    assert!(is_a(&refused, io::ErrorKind::Interrupted), "{refused}");
    let said = refused.to_string();
    assert!(said.contains("Repository::open") && said.contains(left.file().to_str().unwrap()));
    drop(quick(&left.file()).unwrap());
    assert_eq!(look_at(&left.0).unwrap(), sample.before());
}

/// A real process, killed at every call that changes a file.
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
mod killed {
    use super::*;
    use calls::Fault;
    use std::os::unix::process::ExitStatusExt;

    const TEST: &str = "killed::a_killed_writer_leaves_what_can_be_read_or_is_named";
    const CREATE: &str = "create";
    const PUBLISH: &str = "publish";
    /// Publish when the log is full of commits that the database has already.
    const REUSE_LOG: &str = "reuse the log";

    fn write(what: &str, fault: Fault, at: usize, file: &Path) -> usize {
        let sample = Sample::new();
        let mut open = (what != CREATE).then(|| quick(file).unwrap());
        if let (REUSE_LOG, Some(writer)) = (what, &mut open) {
            writer.branch("third", MAIN).unwrap();
            checkpoint(file, "PASSIVE");
        }
        let write = || match open {
            Some(mut writer) => _ = writer.publish(MAIN, &sample.next, &[]).unwrap(),
            None => drop(Repository::create(file, Durability::System).unwrap()),
        };
        calls::with(fault, at, write).1.len()
    }
    /// What the stopped process left, and what became of it.
    #[derive(Default)]
    struct Seen {
        only_header: usize,
        no_index: usize,
        journal: usize,
        read: usize,
    }
    fn judge(what: &str, dir: &Scratch, seen: &mut Seen) {
        let file = dir.file();
        let log = log_len(&file);
        let looked = look_at(&dir.0);
        let copy = dir.copy("look-judge");
        let opened = quick(&copy.file()).and_then(|repository| check_all(&repository));
        match looked {
            Ok(heads) => {
                assert_eq!(heads, opened.unwrap());
                seen.only_header += usize::from(log == Some(LOG_HEADER as u64));
                seen.read += 1;
            }
            Err(e) if is_a(&e, io::ErrorKind::Interrupted) => {
                let has_index = beside(&file, "-shm").exists();
                match log.is_some_and(|len| len > 0) && !has_index {
                    true => seen.no_index += 1,
                    false => {
                        assert!(beside(&file, "-journal").exists());
                        seen.journal += 1;
                    }
                }
                // The advice helps.
                if opened.is_err() {
                    assert_eq!(what, CREATE);
                    drop(Repository::create(&file, Durability::System).unwrap());
                }
                drop(quick(&file).unwrap());
                look_at(&dir.0).unwrap();
            }
            // Killed before there was a repository.
            Err(e) => {
                assert!(what == CREATE && opened.is_err(), "{what}: {e}");
                assert!(
                    is_missing(&e) || is_a(&e, io::ErrorKind::Unsupported),
                    "{e}"
                );
            }
        }
    }
    #[test]
    fn a_killed_writer_leaves_what_can_be_read_or_is_named() {
        if let Some(told) = told() {
            let [what, how, at, file] = &told[..] else {
                panic!("{told:?}")
            };
            let fault = match &how[..] {
                "kill" => Fault::Kill,
                _ => Fault::Tear,
            };
            write(what, fault, at.parse().unwrap(), Path::new(file));
            return;
        }
        let sample = Sample::new();
        let closed = Scratch::new("look-closed");
        drop(sample.publish(&closed.file()));
        let empty = Scratch::new("look-empty");
        let mut seen = Seen::default();
        for what in [CREATE, PUBLISH, REUSE_LOG] {
            let start = if what == CREATE { &empty } else { &closed };
            let calls = write(what, Fault::None, 0, &start.copy("look-count").file());
            assert!(calls > 5, "{what}: {calls}");
            for (how, at) in ["kill", "tear"]
                .into_iter()
                .flat_map(|how| (0..calls).map(move |at| (how, at)))
            {
                let dir = start.copy("look-kill");
                let (at, file) = (at.to_string(), dir.file());
                let tell = [what, how, &at, file.to_str().unwrap()];
                let out = again(TEST, &tell).output().unwrap();
                let is_killed = out.status.signal() == Some(libc::SIGKILL);
                assert!(is_killed || how == "tear" && out.status.success());
                judge(what, &dir, &mut seen);
            }
        }
        let Seen {
            only_header,
            no_index,
            journal,
            read,
        } = seen;
        println!("{read} read, {only_header} with an empty log, {no_index} without index, {journal} with a journal");
        assert!(only_header > 0 && no_index > 0 && journal > 0 && read > 0);
    }
}

fn snapshot(parent: Pin) -> Vec<u8> {
    let node = Node {
        id: 1,
        label: "Device",
        value: 5,
        origin: 1,
    };
    encode(&[(node, &[])], parent, LIMIT).unwrap()
}
#[test]
fn a_kept_journal_sees_what_others_publish() {
    for mode in ["DELETE", "WAL"] {
        let dir = Scratch::new("look-journal");
        drop(Journal::open(&dir.file(), LIMIT).unwrap());
        // A release before 0.8 could give a journal a write-ahead log.
        let database = Connection::open(dir.file()).unwrap();
        let set = format!("PRAGMA journal_mode={mode}");
        database.query_row(&set, [], |_| Ok(())).unwrap();
        drop(database);
        let before = content(&dir.0);
        let mut reader = Journal::read_only(&dir.file(), LIMIT).unwrap();
        assert_eq!(reader.head().unwrap(), Pin::default());
        assert!(content(&dir.0) == before);
        let first = snapshot(Pin::default());
        let refused = reader.publish(Pin::default(), &first);
        assert!(matches!(
            refused,
            Err(journal::Failure::Graph(Error::Unsupported))
        ));
        assert!(content(&dir.0) == before);

        let mut writer = Journal::open(&dir.file(), LIMIT).unwrap();
        let first = writer.publish(Pin::default(), &first).unwrap();
        assert_eq!(reader.head().unwrap(), first, "{mode}");
        drop(writer);
        assert_eq!(reader.head().unwrap(), first, "{mode}");
        assert_eq!(reader.audit(first, 1).unwrap(), 1);
        assert_eq!(pin(&reader.read(first).unwrap()), first);
    }
}
#[test]
fn a_journal_left_by_a_stopped_process_is_named() {
    let live = Scratch::new("look-undo");
    let mut writer = Journal::open(&live.file(), LIMIT).unwrap();
    let first = snapshot(Pin::default());
    let first = writer.publish(Pin::default(), &first).unwrap();
    let database = Connection::open(live.file()).unwrap();
    // Too much to keep in memory, so the file is changed before the end.
    database
        .execute_batch(
            "PRAGMA cache_size=1; BEGIN IMMEDIATE; UPDATE qgraph_v1 SET data=zeroblob(500000);",
        )
        .unwrap();
    let left = live.copy("look-undone");
    let before = content(&left.0);
    let reader = Journal::read_only(&left.file(), LIMIT).unwrap();
    let refused = reader.head().unwrap_err().to_string();
    assert!(refused.contains("a process was stopped here"), "{refused}");
    assert!(refused.contains("Journal::open"), "{refused}");
    assert!(content(&left.0) == before);
    drop(Journal::open(&left.file(), LIMIT).unwrap());
    assert_eq!(reader.head().unwrap(), first);
}
