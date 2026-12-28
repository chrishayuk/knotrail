#![cfg(all(feature = "compute", feature = "sqlite", unix))]
//! What storage does when files are damaged, missing, locked or cannot grow.
#[path = "saved/desk.rs"]
mod desk;
#[cfg(target_os = "macos")]
#[path = "stored/disk.rs"]
mod disk;
#[allow(dead_code)]
mod saved;
#[path = "saved/scratch.rs"]
mod scratch;
mod stored;

use desk::{stored, Desk};
use knotrail::{ordered2::*, Pin};
use rusqlite::{Connection, ErrorCode};
use std::{
    fs,
    io::{self, BufRead, BufReader, Read},
    os::unix::fs::PermissionsExt,
    path::Path,
    process::Stdio,
    thread,
};
use stored::*;

// ---- Damaged and missing files ----

/// Without an audit: each occurrence is as it was, or an error.
fn reads_nothing_wrong(sample: &Sample, store: &Store<'_>, tip: Pin) {
    let Ok(graph) = Graph::open(store, tip) else {
        return;
    };
    let whole = Graph::open(&sample.store, tip).unwrap();
    for id in 1..=NODES {
        if let Ok(found) = graph.get(id) {
            assert_eq!(found, whole.get(id).unwrap());
        }
    }
}
/// Reads everything, and packs what it read. Neither may hide damage. Gives
/// whether a load that checks on use found all data whole, since it does not
/// look at the zeros between objects.
fn is_whole_when_mapped(sample: &Sample, file: &Path) -> bool {
    // A pack of another length is noticed at once.
    let Ok(mut repo) = quick(file) else {
        return false;
    };
    assert!(repo.load(Verify::Now).is_err());
    let packs = repo.packs().unwrap();
    let stores = [repo.load(Verify::OnRead), repo.load_mapped(fs::read)];
    for store in stores {
        let Ok(store) = store else { continue };
        let tips: Vec<_> = sample.before().into_values().collect();
        let mut found = tips.iter().map(|tip| verify_history(&store, *tip, LIMIT));
        if found.all(|found| found.is_ok()) {
            return true;
        }
        tips.iter()
            .for_each(|tip| reads_nothing_wrong(sample, &store, *tip));
        assert!(repo.compact(&store, &[], LIMIT).is_err());
    }
    assert_eq!(repo.packs().unwrap(), packs);
    assert_eq!(heads(&repo), sample.before());
    false
}
#[test]
fn a_damaged_pack_is_refused_and_never_packed_again() {
    let sample = Sample::new();
    let scratch = Scratch::new("pack");
    let repo = sample.publish(&scratch.file());
    let pack = repo.packs().unwrap().remove(0).path;
    drop(repo);
    let whole = fs::read(&pack).unwrap();
    let places = amount(60, 2000) as usize;
    for at in (0..places).map(|n| n * whole.len() / places) {
        let mut changed = whole.clone();
        changed[at] ^= 1 << (at % 8);
        fs::write(&pack, changed).unwrap();
        assert!(!is_whole_when_mapped(&sample, &scratch.file()) || whole[at] == 0);
        fs::write(&pack, &whole[..at]).unwrap();
        assert!(!is_whole_when_mapped(&sample, &scratch.file()));
    }
    fs::remove_file(&pack).unwrap();
    assert!(!is_whole_when_mapped(&sample, &scratch.file()));
    fs::write(&pack, &whole).unwrap();
    fs::set_permissions(&pack, PermissionsExt::from_mode(0o000)).unwrap();
    assert!(!is_whole_when_mapped(&sample, &scratch.file()));
    // Nothing was made worse on the way.
    fs::set_permissions(&pack, PermissionsExt::from_mode(0o600)).unwrap();
    sample.retry(Work::Compact, &scratch.0, false);
}
/// Change bytes of the database itself. SQLite has no digests of its own, so a
/// branch can be found under another name. Its commit cannot be another one.
#[test]
fn a_changed_database_is_refused_or_gives_the_same_commits() {
    let sample = Sample::new();
    let scratch = Scratch::new("database");
    drop(sample.publish(&scratch.file()));
    let whole = fs::read(scratch.file()).unwrap();
    let tips: Vec<_> = sample.before().into_values().collect();
    let (mut refused, mut same, mut renamed) = (0, 0, 0);
    let every = amount(23, 1) as usize;
    let name = b"main".as_slice();
    let named = (0..whole.len() - 4).filter(|at| whole[*at..].starts_with(name));
    let used = (0..whole.len()).filter(|at| whole[*at] != 0);
    for at in used.step_by(every).chain(named) {
        let mut changed = whole.clone();
        changed[at] ^= 1 << (at % 8);
        fs::write(scratch.file(), changed).unwrap();
        for left in ["graph-wal", "graph-shm"] {
            let _ = fs::remove_file(scratch.0.join(left));
        }
        match quick(&scratch.file()).and_then(|repo| check_all(&repo)) {
            Err(_) => refused += 1,
            Ok(heads) if heads == sample.before() => same += 1,
            Ok(heads) => {
                assert_eq!(heads.len(), tips.len());
                assert!(heads.values().all(|tip| tips.contains(tip)));
                renamed += 1;
            }
        }
    }
    println!("{refused} refused, {same} the same, {renamed} with another branch name");
    assert!(refused > 0 && renamed > 0);
}
/// A log that lost its end gives an earlier state. That state is complete.
#[test]
fn a_cut_or_damaged_log_gives_a_complete_earlier_state() {
    let sample = Sample::new();
    let left = sample.left_behind("log");
    let log = left.0.join("graph-wal");
    let whole = fs::read(&log).unwrap();
    let mut found = vec![];
    let places = amount(60, 1000) as usize;
    for at in (0..=places).map(|n| n * whole.len() / places) {
        let mut changed = whole.clone();
        if let Some(byte) = changed.get_mut(at) {
            *byte ^= 0x10;
        }
        for bytes in [&whole[..at], &changed[..]] {
            let scratch = left.copy("cut");
            fs::write(scratch.0.join("graph-wal"), bytes).unwrap();
            let heads = complete(&scratch.file());
            assert!(heads.len() < 2 || heads.contains_key(SIDE));
            found.push(heads);
        }
    }
    assert!(found.contains(&sample.before()) && found.contains(&Heads::new()));
}
/// Somebody lays an old log beside a newer database, for example with a backup
/// of single files. SQLite takes the log for its own. The old heads come back
/// and are complete, so only a pin kept elsewhere can tell.
#[test]
fn an_old_log_brings_back_old_heads_without_an_error() {
    let sample = Sample::new();
    let old = sample.left_behind("old-log");
    let new = old.copy("new-database");
    sample.work(Work::Publish, &new.0).unwrap();
    assert!(!new.0.join("graph-wal").exists());
    assert_eq!(complete(&new.file()), sample.after());
    fs::copy(old.0.join("graph-wal"), new.0.join("graph-wal")).unwrap();
    assert_eq!(complete(&new.file()), sample.before());
}
#[test]
fn what_cannot_be_opened_is_an_error() {
    let sample = Sample::new();
    let scratch = Scratch::new("closed");
    drop(sample.publish(&scratch.file()));
    let set = |path: &Path, mode| {
        fs::set_permissions(path, PermissionsExt::from_mode(mode)).unwrap();
    };
    for (path, mode, back) in [
        (scratch.file(), 0o000, 0o600),
        (scratch.file(), 0o400, 0o600),
        (scratch.0.clone(), 0o500, 0o700),
    ] {
        set(&path, mode);
        // A backup only needs to read.
        let works = Work::of_repository().filter(|work| mode != 0o400 || *work != Work::Backup);
        for work in works {
            assert!(sample.work(work, &scratch.0).is_err(), "{mode:o} {work:?}");
        }
        set(&path, back);
        // SQLite gives them the mode of the database, and they stay.
        for left in ["graph-wal", "graph-shm"].map(|name| scratch.0.join(name)) {
            if left.exists() {
                set(&left, 0o600);
            }
        }
        assert!(!sample.check(&scratch.0));
    }
    let nowhere = scratch.0.join("nowhere").join("graph");
    assert!(quick(&nowhere).is_err());
    sample.work(Work::Publish, &scratch.0).unwrap();
}

// ---- Locks and limits ----

fn is_busy(failure: &Failure) -> bool {
    let Failure::Database(e) = failure else {
        return false;
    };
    e.sqlite_error_code() == Some(ErrorCode::DatabaseBusy)
}
#[test]
fn a_process_that_holds_the_locks() {
    let Some(told) = told() else { return };
    let locked: Vec<_> = told
        .iter()
        .map(|file| Connection::open(file).unwrap())
        .collect();
    for db in &locked {
        db.execute_batch("BEGIN IMMEDIATE").unwrap();
    }
    println!("locked");
    io::stdin().read_to_end(&mut vec![]).unwrap();
}
#[test]
fn a_lock_of_another_process_is_reported_and_stops_no_reader() {
    let sample = Sample::new();
    let mut desk = Desk::new();
    let sessions = desk.sessions(desk::ROOMY);
    let mut session = saved::observed(&desk.graph(), 1..=2);
    sessions
        .save(&mut desk.repo, desk::NAME, &mut session)
        .unwrap();
    session.observe(&desk.graph(), [(1, 3)]).unwrap();

    let works = [Work::Publish, Work::PublishPacked, Work::Compact];
    let places = works.map(|work| (work, Scratch::new("locked")));
    let mut files = vec![desk.scratch.0.join("graph")];
    for (_, scratch) in &places {
        drop(sample.publish(&scratch.file()));
        files.push(scratch.file());
    }
    let files: Vec<_> = files.iter().map(|f| f.to_str().unwrap()).collect();
    let mut holder = again("a_process_that_holds_the_locks", &files);
    let mut holder = holder.stdin(Stdio::piped()).spawn().unwrap();
    let mut said = BufReader::new(holder.stdout.take().unwrap()).lines();
    assert!(said.any(|line| line.unwrap().contains("locked")));
    // Each waits as long as SQLite is told to, so they wait together.
    thread::scope(|scope| {
        for (work, scratch) in &places {
            let sample = &sample;
            scope.spawn(move || {
                let mut repo = quick(&scratch.file()).unwrap();
                let refused = sample.act(&mut repo, *work, &scratch.0).unwrap_err();
                assert!(is_busy(&refused), "{work:?} {refused:?}");
                assert_eq!(check_all(&repo).unwrap(), sample.before());
            });
        }
        let refused = sessions.save(&mut desk.repo, desk::NAME, &mut session);
        let refused = stored(refused).unwrap_err();
        assert!(is_busy(&refused), "{refused:?}");
        assert_eq!(desk.open(&sessions, saved::LIMITS).ticks(), 2);
    });
    drop(holder.stdin.take());
    said.for_each(|line| _ = line.unwrap());
    assert!(holder.wait().unwrap().success());
    for (work, scratch) in &places {
        sample.retry(*work, &scratch.0, false);
    }
    sessions
        .save(&mut desk.repo, desk::NAME, &mut session)
        .unwrap();
    assert_eq!(desk.open(&sessions, saved::LIMITS).ticks(), 3);
}
/// Works while no file may grow beyond a size.
#[test]
fn a_process_with_a_limit() {
    let Some(told) = told() else { return };
    let limit = told[1].parse().unwrap();
    let sample = Sample::new();
    // SAFETY: the limit is a valid one, and nothing else runs here.
    unsafe {
        libc::signal(libc::SIGXFSZ, libc::SIG_IGN);
        let limit = libc::rlimit {
            rlim_cur: limit,
            rlim_max: limit,
        };
        assert_eq!(libc::setrlimit(libc::RLIMIT_FSIZE, &limit), 0);
    }
    let work = Work::ALL[told[0].parse::<usize>().unwrap()];
    match sample.work(work, Path::new(&told[2])) {
        Ok(()) => println!("done"),
        Err(e) => println!("refused {e:?}"),
    }
}
#[test]
fn a_file_that_may_not_grow_is_reported_and_loses_nothing() {
    let sample = Sample::new();
    let left = sample.left_behind("limit");
    for work in Work::of_repository() {
        let (mut done, mut refused) = (0, 0);
        for limit in [
            1000,
            10_000,
            18_000,
            34_000,
            60_000,
            99_500,
            105_000,
            1 << 20,
        ] {
            let scratch = left.copy("limited");
            let tell = [&(work as usize).to_string(), &limit.to_string()];
            let tell = [
                &tell.map(String::as_str)[..],
                &[scratch.0.to_str().unwrap()],
            ]
            .concat();
            let out = again("a_process_with_a_limit", &tell).output().unwrap();
            let said = String::from_utf8(out.stdout).unwrap();
            assert!(out.status.success(), "{said}");
            let is_after = sample.check(&scratch.0);
            if said.contains("done") {
                assert_eq!(is_after, work.shows());
                done += 1;
            } else {
                assert!(said.contains("refused") && !is_after, "{said}");
                refused += 1;
            }
            sample.retry(work, &scratch.0, is_after);
        }
        println!("{work:?}: {done} done, {refused} refused");
        assert!(done > 0 && refused > 0);
    }
}

// ---- A full disk ----

#[cfg(target_os = "macos")]
#[test]
fn a_full_disk_is_reported_and_loses_nothing() {
    let disk = disk::Disk::new();
    let sample = Sample::new();
    let left = sample.left_behind("full");
    for work in Work::of_repository() {
        let (mut done, mut refused) = (0, 0);
        for room in [0, 4, 16, 36, 44, 56, 72, 120, 400] {
            let dir = disk.path().join("work");
            fs::create_dir(&dir).unwrap();
            copy_files(&left.0, &dir);
            let filler = disk.fill(room * 1024);
            let out = sample.work(work, &dir);
            fs::remove_file(filler).unwrap();
            let is_after = sample.check(&dir);
            match out {
                Ok(()) => {
                    assert_eq!(is_after, work.shows());
                    done += 1;
                }
                Err(_) => {
                    assert!(!is_after);
                    refused += 1;
                }
            }
            sample.retry(work, &dir, is_after);
            fs::remove_dir_all(dir).unwrap();
        }
        println!("{work:?}: {done} done, {refused} refused");
        assert!(done > 0 && refused > 0);
    }
}
