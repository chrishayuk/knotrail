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
use knotrail::{
    compute::{tables, Sessions},
    ordered2::*,
    Error, Pin,
};
use rusqlite::{Connection, ErrorCode};
use std::{
    fs,
    io::{self, BufRead, BufReader, Read},
    os::unix::fs::PermissionsExt,
    path::Path,
    process::Stdio,
    sync::Arc,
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
/// Every object of the pack hidden, by each kind of damage that can hide it: a changed bit
/// in its digest, and the entry of its neighbour in place of its own.
fn hidden(whole: &[u8], id: &Pin) -> [Vec<u8>; 2] {
    const HEADER: usize = 32;
    const ENTRY: usize = 48;
    let is_it = |at: &usize| whole[HEADER + ENTRY * at..][..32] == *id;
    let at = (0..).find(is_it).unwrap();
    let place = |at: usize| HEADER + ENTRY * at..HEADER + ENTRY * (at + 1);
    let (mut bit, mut copied) = (whole.to_vec(), whole.to_vec());
    bit[place(at).start + 31] ^= 1;
    copied.copy_within(place(if at == 0 { 1 } else { at - 1 }), place(at).start);
    [bit, copied]
}
/// An object that is in a pack is never said to be missing because the directory of the
/// pack is damaged, however it is read. What is really missing is.
#[test]
fn a_damaged_directory_of_a_pack_hides_nothing() {
    let sample = Sample::new();
    let scratch = Scratch::new("directory");
    let mut repo = sample.publish(&scratch.file());
    let pack = repo.packs().unwrap().remove(0).path;
    let whole = fs::read(&pack).unwrap();
    let first = sample.first.pin();
    let is_damaged = |e: &Failure| matches!(e, Failure::Graph(Error::Damaged));
    // Where only a pin was given, the store has to know the commit.
    let known = &sample.store;
    for (n, damaged) in hidden(&whole, &first).into_iter().enumerate() {
        fs::write(&pack, damaged).unwrap();
        let mut again = quick(&scratch.file()).unwrap();
        for store in [again.load(Verify::OnRead), again.load_mapped(fs::read)] {
            let store = store.unwrap();
            for _ in 0..2 {
                assert_eq!(Graph::open(&store, first).unwrap_err(), Error::Damaged);
            }
            // Damage of a pack takes nothing from what lies elsewhere.
            Graph::open(&store, sample.main.pin()).unwrap();
            let refused = again.branch_at("early", first, &store).unwrap_err();
            assert!(is_damaged(&refused), "{refused:?}");
        }
        let refused = again.branch_at("early", first, known).unwrap_err();
        assert!(is_damaged(&refused), "{n}: {refused:?}");
        assert_eq!(heads(&again), sample.before());
    }
    fs::write(&pack, &whole).unwrap();
    let absent = sample.next.pin();
    for store in [repo.load(Verify::OnRead), repo.load_mapped(fs::read)] {
        let store = store.unwrap();
        assert_eq!(Graph::open(&store, absent).unwrap_err(), Error::Missing);
    }
    let mut knows = Store::new();
    sample.first.clone().admit(&mut knows).unwrap();
    sample.main.clone().admit(&mut knows).unwrap();
    sample.next.clone().admit(&mut knows).unwrap();
    let refused = repo.branch_at("early", absent, &knows).unwrap_err();
    assert!(
        matches!(refused, Failure::Graph(Error::Missing)),
        "{refused:?}"
    );
    repo.branch_at("early", first, known).unwrap();
}
/// Change bytes of the database itself. SQLite has no digests of its own, but the
/// repository compares its lists with their sums. So no branch is lost or found under
/// another name.
#[test]
fn a_changed_database_is_refused_or_gives_the_same_branches() {
    let sample = Sample::new();
    let scratch = Scratch::new("database");
    drop(sample.publish(&scratch.file()));
    let whole = fs::read(scratch.file()).unwrap();
    let (mut refused, mut same) = (0, 0);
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
            Ok(heads) => {
                assert_eq!(heads, sample.before(), "byte {at}");
                same += 1;
            }
        }
    }
    println!("{refused} refused, {same} the same");
    assert!(refused > 0 && same > 0);
}
/// Each page that is a leaf of a tree, with two of its rows exchanged, one of them there
/// twice, or the last ones cut off.
fn with_other_rows(whole: &[u8]) -> Vec<(String, Vec<u8>)> {
    const PAGE: usize = 4096;
    /// Before the first page.
    const HEADER: usize = 100;
    /// Before the places of the rows, which take two bytes each.
    const LEAF: usize = 8;
    let mut out = vec![];
    for page in 0..whole.len() / PAGE {
        let at = page * PAGE + if page == 0 { HEADER } else { 0 };
        if !matches!(whole[at], 0x0a | 0x0d) {
            continue;
        }
        let rows = usize::from(u16::from_be_bytes([whole[at + 3], whole[at + 4]]));
        let place = |row: usize| at + LEAF + 2 * row..at + LEAF + 2 * row + 2;
        for i in 0..rows.min(6) {
            for j in (0..rows.min(6)).filter(|j| *j != i) {
                let mut bytes = whole.to_vec();
                bytes[place(i)].copy_from_slice(&whole[place(j)]);
                out.push((format!("page {page}, row {i} is {j}"), bytes.clone()));
                if i < j {
                    bytes[place(j)].copy_from_slice(&whole[place(i)]);
                    out.push((format!("page {page}, rows {i} and {j} exchanged"), bytes));
                }
            }
            let mut bytes = whole.to_vec();
            bytes[at + 3..at + 5].copy_from_slice(&u16::try_from(i).unwrap().to_be_bytes());
            out.push((format!("page {page} has {i} rows"), bytes));
        }
    }
    out
}
/// One tick more of the saved session, or the first one.
fn observe_and_save(repo: &mut Repository, sample: &Sample, runs: Pin) -> Option<()> {
    let store = &sample.store;
    let g = Graph::open(store, runs).ok()?;
    let sessions = Arc::new(Sessions::of(repo, saved::Bytes, saved::ROOMY).ok()?);
    let found = sessions.open(repo, saved::NAME, saved::Sums, store, saved::LIMITS);
    let mut session = match found.ok()? {
        Some(session) => session,
        None => saved::observed(&g, []),
    };
    session.observe(&g, [(1, 5)]).ok()?;
    sessions.save(repo, saved::NAME, &mut session).ok()
}
/// What somebody finds who opens the file, each answer by itself.
fn answers(file: &Path) -> [(&'static str, Option<String>); 4] {
    let session = |repo: &Repository| {
        let mut db = Connection::open(file).ok()?;
        let tx = db.transaction().ok()?;
        let row = tables::look(&tx, &repo.lineage(), saved::NAME).ok()?;
        Some(format!("{:?}", row.map(|row| row.ticks)))
    };
    let repo = quick(file).ok();
    let ask = |answer: fn(&Repository) -> Option<String>| repo.as_ref().and_then(answer);
    [
        (
            "branches",
            ask(|r| Some(format!("{:?}", r.branches().ok()?))),
        ),
        (
            "notes",
            ask(|r| Some(format!("{:?}", r.notes("why").ok()?))),
        ),
        (
            "commits",
            ask(|r| Some(format!("{:?}", check_all(r).ok()?))),
        ),
        ("session", repo.as_ref().and_then(session)),
    ]
}
/// SQLite does not say that a tree is out of order, and a search in it can miss a row.
/// Whoever is told that something was saved finds it, or was told of damage before.
#[test]
fn no_write_to_a_damaged_database_is_acknowledged_and_lost() {
    type Act = fn(&mut Repository, &Sample, Pin) -> Option<()>;
    let note = |text: &str| Note {
        kind: "why".into(),
        data: text.into(),
    };
    let mut sample = Sample::new();
    let runs = saved::graph(&mut sample.store);
    let scratch = Scratch::new("rows");
    let mut repo = sample.publish(&scratch.file());
    repo.compact(&sample.store, &[runs], LIMIT).unwrap();
    repo.branch_at("third", runs, &sample.store).unwrap();
    observe_and_save(&mut repo, &sample, runs).unwrap();
    repo.add_notes(&["one", "two", "three"].map(note)).unwrap();
    drop(repo);
    let whole = fs::read(scratch.file()).unwrap();
    let acts: [(&str, Act); 6] = [
        ("publish", |r, s, _| {
            r.publish(MAIN, &s.next, &[]).map(drop).ok()
        }),
        ("publish packed", |r, s, _| {
            r.publish_packed(MAIN, &s.next, &[]).map(drop).ok()
        }),
        ("compact", |r, s, runs| {
            r.compact(&s.store, &[runs], LIMIT).map(drop).ok()
        }),
        ("branch", |r, _, _| r.branch("new", MAIN).map(drop).ok()),
        ("note", |r, _, _| {
            let (kind, data) = ("why".into(), b"four".to_vec());
            r.add_notes(&[Note { kind, data }]).map(drop).ok()
        }),
        ("save", observe_and_save),
    ];
    let after = acts.map(|(_, act)| {
        let healthy = scratch.copy("healthy");
        act(&mut quick(&healthy.file()).unwrap(), &sample, runs).unwrap();
        answers(&healthy.file())
    });
    let healthy = answers(&scratch.file());
    let (mut done, mut refused) = (0, 0);
    // The sums do not show an exchange, so these are tried each time.
    let is_all = amount(0, 1) == 1;
    let damages = with_other_rows(&whole).into_iter();
    for (damage, bytes) in damages.filter(|(what, _)| is_all || what.ends_with("exchanged")) {
        let damaged = scratch.copy("damaged");
        fs::write(damaged.file(), bytes).unwrap();
        let before = answers(&damaged.file());
        for ((what, was), (_, right)) in before.iter().zip(&healthy) {
            assert!(was.is_none() || was == right, "{damage}: {what} {was:?}");
        }
        for ((name, act), after) in acts.iter().zip(&after) {
            let live = damaged.copy("written");
            let Ok(mut repo) = quick(&live.file()) else {
                continue;
            };
            if act(&mut repo, &sample, runs).is_none() {
                refused += 1;
                continue;
            }
            drop(repo);
            done += 1;
            let now = answers(&live.file());
            for (((what, now), (_, right)), (_, was)) in now.iter().zip(after).zip(&before) {
                let is_known = now.is_none() && was.is_none();
                assert!(is_known || now == right, "{damage}, {name}: {what} {now:?}");
            }
        }
    }
    println!("{done} done, {refused} refused");
    assert!(done > 0 && refused > 0);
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

    let works = Work::of_repository().filter(|work| *work != Work::Backup);
    let places: Vec<_> = works.map(|work| (work, Scratch::new("locked"))).collect();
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
            // It failed once on a runner, opening again with the room back (#186). If it
            // does again, it says where.
            let said = || format!("{work:?} with {room} KiB of room, {}", free(&dir));
            let is_after = said_on_panic(said, || sample.check(&dir));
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
            said_on_panic(said, || sample.retry(work, &dir, is_after));
            fs::remove_dir_all(dir).unwrap();
        }
        println!("{work:?}: {done} done, {refused} refused");
        assert!(done > 0 && refused > 0);
    }
}
/// How much room the file system of a path has now.
#[cfg(target_os = "macos")]
fn free(path: &Path) -> String {
    let name = std::ffi::CString::new(path.as_os_str().as_encoded_bytes()).unwrap();
    let mut found: libc::statvfs = unsafe { std::mem::zeroed() };
    // SAFETY: the name ends in a zero, and the function fills in only what it is given.
    match unsafe { libc::statvfs(name.as_ptr(), &mut found) } {
        0 => format!("{} KiB free", found.f_bavail as u64 * found.f_frsize / 1024),
        _ => format!("room unknown: {}", io::Error::last_os_error()),
    }
}
/// What `run` gives, and if it panics, what `said` says first.
#[cfg(target_os = "macos")]
fn said_on_panic<T>(said: impl Fn() -> String, run: impl FnOnce() -> T) -> T {
    let run = std::panic::AssertUnwindSafe(run);
    std::panic::catch_unwind(run).unwrap_or_else(|panic| {
        eprintln!("while checking after {}", said());
        std::panic::resume_unwind(panic)
    })
}
