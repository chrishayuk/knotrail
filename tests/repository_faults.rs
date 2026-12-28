#![cfg(all(feature = "compute", feature = "sqlite", unix))]
//! Faults that made a repository or a saved session lose data, or say that
//! something was done when it was not.
#[cfg(any(all(target_os = "macos", target_arch = "aarch64"), target_os = "linux"))]
#[allow(dead_code)]
#[cfg_attr(target_os = "macos", path = "stored/calls.rs")]
#[cfg_attr(target_os = "linux", path = "stored/calls_linux.rs")]
mod calls;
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
use knotrail::{ordered2::*, Error, Pin};
use std::{
    collections::BTreeSet,
    fmt::Debug,
    fs, io,
    path::{Path, PathBuf},
    sync::Barrier,
    thread,
};
use stored::*;

const LEFT: &str = "left";
const RIGHT: &str = "right";

fn kind<T>(out: Result<T, Failure>) -> io::ErrorKind {
    match out.err().expect("an error") {
        Failure::Io(e) => e.kind(),
        other => panic!("{other:?}"),
    }
}
/// A repository with branches for two that work at the same time.
fn shared(name: &str) -> Scratch {
    let scratch = Scratch::new(name);
    let mut repo = Sample::new().publish(&scratch.file());
    for branch in [LEFT, RIGHT] {
        repo.branch(branch, MAIN).unwrap();
    }
    scratch
}
/// A large commit, so that writing its pack takes a while.
fn next(store: &Store<'_>, head: Pin, value: i64) -> Commit {
    let edits: Vec<_> = (1..=1500).map(|id| put(id, value)).collect();
    commit(store, &[head], &edits).unwrap()
}
#[test]
fn two_that_publish_packs_in_one_process_do_not_mix_their_files() {
    let scratch = shared("packers");
    let work = |branch: &str| {
        let mut repo = quick(&scratch.file()).unwrap();
        let mut store = repo.load(Verify::Now).unwrap();
        let mut head = repo.head(branch).unwrap().unwrap();
        for n in 0..amount(10, 200) as i64 {
            let next = next(&store, head, 10 * n + branch.len() as i64);
            head = repo.publish_packed(branch, &next, &[]).unwrap();
            next.admit(&mut store).unwrap();
        }
        head
    };
    let tips = thread::scope(|scope| {
        let running = [LEFT, RIGHT].map(|branch| scope.spawn(move || work(branch)));
        running.map(|one| one.join())
    });
    // First, because a damaged pack is worse than a refused publication.
    let heads = complete(&scratch.file());
    for (branch, tip) in [LEFT, RIGHT].into_iter().zip(tips) {
        assert_eq!(heads[branch], tip.unwrap());
    }
}
/// Each round one publishes a pack while the other compacts.
#[test]
fn publishing_and_compacting_in_one_process_do_not_mix_their_files() {
    let scratch = shared("both");
    let mut publisher = quick(&scratch.file()).unwrap();
    let mut packer = quick(&scratch.file()).unwrap();
    let (rounds, mut packed) = (amount(30, 300), 0);
    for round in 0..rounds {
        let store = quick(&scratch.file()).unwrap().load(Verify::Now).unwrap();
        let head = publisher.head(LEFT).unwrap().unwrap();
        let next = next(&store, head, round as i64);
        let start = Barrier::new(2);
        let (published, compacted) = thread::scope(|scope| {
            let publish = scope.spawn(|| {
                start.wait();
                publisher.publish_packed(LEFT, &next, &[])
            });
            start.wait();
            let compacted = packer.compact(&store, &[], LIMIT);
            (publish.join().unwrap(), compacted)
        });
        let repo = quick(&scratch.file()).unwrap();
        let store = repo.load(Verify::Now).unwrap();
        let head = repo.head(LEFT).unwrap().unwrap();
        audit(&store, head).unwrap();
        assert_eq!(head, published.unwrap());
        match compacted {
            Ok(_) => packed += 1,
            // The publication came first, and the store does not have it.
            Err(Failure::Graph(Error::Missing)) => {}
            Err(e) => panic!("{e:?}"),
        }
        for path in repo.unreferenced().unwrap() {
            fs::remove_file(path).unwrap();
        }
    }
    complete(&scratch.file());
    println!("{packed} compactions during {rounds} publications");
    assert!(packed > 0);
}

// ---- Backups ----

#[test]
fn a_backup_that_failed_can_be_made_again() {
    let sample = Sample::new();
    let scratch = Scratch::new("again");
    let repo = sample.publish(&scratch.file());
    let pack = repo.packs().unwrap().remove(0).path;
    let aside = scratch.0.join("aside");
    fs::rename(&pack, &aside).unwrap();
    let to = backup_in(&scratch.0);
    let count = || fs::read_dir(&scratch.0).unwrap().count();
    let before = count();
    assert_eq!(kind(repo.backup(&to)), io::ErrorKind::NotFound);
    assert_eq!(count(), before, "a failed backup leaves nothing");
    fs::rename(aside, pack).unwrap();
    assert_eq!(
        check_all(&repo.backup(&to).unwrap()).unwrap(),
        sample.before()
    );
}
#[test]
fn a_backup_takes_no_name_that_is_in_use() {
    let sample = Sample::new();
    let scratch = Scratch::new("taken");
    let mut repo = sample.publish(&scratch.file());
    let to = backup_in(&scratch.0);
    repo.backup(&to).unwrap();
    repo.publish(MAIN, &sample.next, &[]).unwrap();
    assert_eq!(kind(repo.backup(&to)), io::ErrorKind::AlreadyExists);
    assert_eq!(complete(&to), sample.before());
    // The log of a lost database would be read as part of the backup.
    for left in ["other-wal", "other-journal"] {
        let left = scratch.0.join(left);
        fs::write(&left, "old").unwrap();
        let refused = repo.backup(&scratch.0.join("other"));
        assert_eq!(kind(refused), io::ErrorKind::AlreadyExists);
        fs::remove_file(left).unwrap();
    }
    repo.backup(&scratch.0.join("other")).unwrap();
}
/// Told where to stop while it makes a backup.
#[cfg(any(all(target_os = "macos", target_arch = "aarch64"), target_os = "linux"))]
#[test]
fn a_process_that_makes_a_backup() {
    let Some(told) = told() else { return };
    let sample = Sample::new();
    let at = told[0].parse().unwrap();
    let run = || sample.work(Work::Backup, Path::new(&told[1]));
    calls::with(calls::Fault::Kill, at, run).0.unwrap();
}
#[cfg(any(all(target_os = "macos", target_arch = "aarch64"), target_os = "linux"))]
#[test]
fn a_backup_is_complete_or_not_there_wherever_the_process_stops() {
    use std::os::unix::fs::PermissionsExt;
    let sample = Sample::new();
    let files = sample.left_behind("stopped");
    let (mut without, mut with, mut leftovers) = (0, 0, 0);
    let mut unreadable = vec![];
    for at in 0.. {
        let scratch = files.copy("stopped");
        let tell = [&at.to_string(), scratch.0.to_str().unwrap()];
        let out = again("a_process_that_makes_a_backup", &tell).output();
        let is_done = out.unwrap().status.success();
        let copy = backup_in(&scratch.0);
        if copy.exists() {
            with += 1;
        } else {
            without += 1;
            sample.work(Work::Backup, &scratch.0).unwrap();
        }
        // Whoever restores it can have it on a disk that cannot be written.
        let was = fs::metadata(&scratch.0).unwrap().permissions();
        fs::set_permissions(&scratch.0, fs::Permissions::from_mode(0o555)).unwrap();
        let read = Repository::look(&copy, check_all);
        fs::set_permissions(&scratch.0, was).unwrap();
        match read {
            Ok(heads) => assert_eq!(heads, sample.before(), "stopped at {at}"),
            Err(e) => unreadable.push(format!("{at}: {e}")),
        }
        assert_eq!(complete(&copy), sample.before(), "stopped at {at}");
        // Whatever the first attempt left is named and does no harm.
        let made = quick(&copy).unwrap();
        for path in made.unreferenced().unwrap() {
            fs::remove_file(path).unwrap();
            leftovers += 1;
        }
        // What a stopped backup left has a number that no repository has.
        let number = named(&made, "").replace("graph", "copy");
        let files = fs::read_dir(&scratch.0).unwrap();
        let names = files.map(|e| e.unwrap().file_name().into_string().unwrap());
        let names: Vec<_> = names.filter(|name| name.starts_with("copy")).collect();
        let is_ours = |name: &&String| *name == "copy" || name.starts_with(&number);
        assert_eq!(names.iter().filter(is_ours).count(), 2, "{at}: {names:?}");
        leftovers += names.len() - 2;
        if is_done {
            break;
        }
    }
    println!("{without} without a backup, {with} with one, {leftovers} files left");
    assert!(without > 0 && with > 1 && leftovers > 0);
    assert!(unreadable.is_empty(), "{unreadable:#?}");
}

// ---- Lost files ----

/// Take the files away from an open database, in each of these ways.
const GONE: [&str; 3] = ["directory renamed", "database removed", "database replaced"];
fn take_away(how: &str, file: &Path) {
    let dir = file.parent().unwrap();
    let other = dir.join("other");
    match how {
        "directory renamed" => fs::rename(dir, dir.with_extension("aside")).unwrap(),
        "database removed" => fs::remove_file(file).unwrap(),
        _ => {
            fs::copy(file, &other).unwrap();
            fs::rename(other, file).unwrap();
        }
    }
}
fn clean_up(dir: &Path) {
    let _ = fs::remove_dir_all(dir.with_extension("aside"));
}
#[test]
fn a_write_that_nobody_can_find_is_no_success() {
    type Write = fn(&Sample, &mut Repository) -> Result<(), Failure>;
    let writes: [(&str, Write); 6] = [
        ("publish", |s, r| r.publish(MAIN, &s.next, &[]).map(drop)),
        ("publish_packed", |s, r| {
            r.publish_packed(MAIN, &s.next, &[]).map(drop)
        }),
        ("compact", |s, r| r.compact(&s.store, &[], LIMIT).map(drop)),
        ("branch", |_, r| r.branch("new", MAIN).map(drop)),
        ("branch_at", |s, r| {
            let tip = r.head(MAIN)?.unwrap();
            r.branch_at("new", tip, &s.store).map(drop)
        }),
        ("add_notes", |_, r| {
            let (kind, data) = ("why".into(), vec![1]);
            r.add_notes(&[Note { kind, data }])
        }),
    ];
    let sample = Sample::new();
    for how in GONE {
        for (name, write) in writes {
            let scratch = sample.left_behind("gone");
            let mut repo = quick(&scratch.file()).unwrap();
            take_away(how, &scratch.file());
            let out = write(&sample, &mut repo);
            clean_up(&scratch.0);
            let refused = out.expect_err(&format!("{how} {name}"));
            assert_eq!(kind::<()>(Err(refused)), io::ErrorKind::NotFound);
        }
    }
}
#[test]
fn a_save_that_nobody_can_find_is_no_success() {
    for how in GONE {
        for ticks in [2, 3] {
            let mut desk = Desk::new();
            let sessions = desk.sessions(desk::ROOMY);
            let mut session = saved::observed(&desk.graph(), 1..=2);
            sessions
                .save(&mut desk.repo, desk::NAME, &mut session)
                .unwrap();
            // Also if there is nothing new to save.
            for value in 3..=ticks {
                session.observe(&desk.graph(), [(1, value)]).unwrap();
            }
            take_away(how, &desk.scratch.0.join("graph"));
            let refused = sessions.save(&mut desk.repo, desk::NAME, &mut session);
            clean_up(&desk.scratch.0);
            let refused = kind(stored(refused));
            assert_eq!(refused, io::ErrorKind::NotFound, "{how} {ticks}");
            // The session itself goes on.
            session.observe(&desk.graph(), [(1, 4)]).unwrap();
        }
    }
}
/// Changing the directory of the process is no loss.
#[test]
fn a_process_in_another_directory() {
    let Some(told) = told() else { return };
    std::env::set_current_dir(&told[0]).unwrap();
    let sample = Sample::new();
    let mut repo = quick(Path::new("graph")).unwrap();
    std::env::set_current_dir("/").unwrap();
    repo.publish(MAIN, &sample.next, &[]).unwrap();
}
#[test]
fn a_relative_path_still_finds_its_file_from_another_directory() {
    let sample = Sample::new();
    let scratch = sample.left_behind("relative");
    let tell = [scratch.0.to_str().unwrap()];
    let out = again("a_process_in_another_directory", &tell).output();
    assert!(out.as_ref().unwrap().status.success(), "{out:?}");
    assert_eq!(complete(&scratch.file()), sample.after());
}
fn message<T: Debug>(out: Result<T, Failure>) -> String {
    out.unwrap_err().to_string()
}
/// The packs are still there and only the database is lost. An empty
/// repository in its place would name them as files that nobody needs.
#[test]
fn a_lost_database_is_not_an_empty_repository() {
    let sample = Sample::new();
    let scratch = Scratch::new("lost");
    drop(sample.publish(&scratch.file()));
    let whole = fs::read(scratch.file()).unwrap();
    fs::remove_file(scratch.file()).unwrap();
    let create = || Repository::create(&scratch.file(), Durability::System).map(drop);
    let open = || quick(&scratch.file()).map(drop);
    assert_eq!(kind(create()), io::ErrorKind::AlreadyExists);
    assert_eq!(kind(open()), io::ErrorKind::NotFound);
    assert!(!scratch.file().exists());
    assert!(message(create()).contains("there are packs"));
    assert!(message(open()).contains("the database is lost"));
    // With it everything is there again.
    fs::write(scratch.file(), whole).unwrap();
    assert_eq!(complete(&scratch.file()), sample.before());
    // A lost pack is named.
    let repo = quick(&scratch.file()).unwrap();
    let lost = repo.packs().unwrap().remove(0).path;
    fs::remove_file(&lost).unwrap();
    let missing = repo.load(Verify::Now).map(drop);
    assert!(message(missing).contains(lost.to_str().unwrap()));
    // Another repository in the directory is no reason to refuse.
    let other = scratch.0.join("grap");
    Repository::create(&other, Durability::System).unwrap();
    fs::remove_file(scratch.file()).unwrap();
    create().unwrap();
}

// ---- Files of others ----

/// Another repository whose name begins with ours is not ours.
#[test]
fn a_repository_leaves_the_files_of_its_neighbours_alone() {
    let sample = Sample::new();
    let scratch = Scratch::new("neighbours");
    let pin = "ab".repeat(32);
    let others = [
        "graph.v2.7-0.partial".into(),
        format!("graph.v2.{pin}.pack"),
        format!("graph.{pin}0.pack"),
        format!("graph.{}.pack", "EF".repeat(32)),
        "graph.old.pack".into(),
        "graph.7-.partial".into(),
        "graph.7-0-0.partial".into(),
        "graph.partial".into(),
        "graph.7-0.partial".into(),
    ];
    let next = sample.publish(&scratch.0.join("graph.v2"));
    let packs = next.packs().unwrap();
    for name in &others {
        fs::write(scratch.0.join(name), "of somebody else").unwrap();
    }
    let repo = sample.publish(&scratch.file());
    assert_eq!(repo.unreferenced().unwrap(), Vec::<PathBuf>::new());
    let ours = [
        named(&repo, "7-0.partial"),
        named(&repo, "7-0.partial-journal"),
        named(&repo, &format!("{}.pack", "cd".repeat(32))),
    ];
    let dir = fs::canonicalize(&scratch.0).unwrap();
    let ours: BTreeSet<_> = ours.map(|name: String| dir.join(name)).into();
    for path in &ours {
        fs::write(path, "left").unwrap();
    }
    let found: BTreeSet<_> = repo.unreferenced().unwrap().into_iter().collect();
    assert_eq!(found, ours);
    assert_eq!(next.packs().unwrap(), packs);
    assert_eq!(check_all(&next).unwrap(), sample.before());
}
/// In a process that has not packed yet, so its numbers begin at zero.
#[test]
fn a_process_whose_names_are_taken() {
    let Some(told) = told() else { return };
    let dir = Path::new(&told[0]);
    let sample = Sample::new();
    let taken = |name: &str, n: u64, end: &str| {
        dir.join(format!("{name}.{}-{n}.{end}", std::process::id()))
    };
    // As if another process with this number wrote them on the same volume.
    let mut others = vec![];
    let mut repo = quick(&dir.join("graph")).unwrap();
    let name = named(&repo, "");
    let name = name.trim_end_matches('.');
    for n in 0..20 {
        others.push(taken(name, n, "partial"));
        others.push(taken(name, 20 + n, "partial-journal"));
    }
    for path in &others {
        fs::write(path, "of somebody else").unwrap();
    }
    repo.publish_packed(MAIN, &sample.next, &[]).unwrap();
    let store = repo.load(Verify::Now).unwrap();
    repo.compact(&store, &[], LIMIT).unwrap();
    repo.backup(&backup_in(dir)).unwrap();
    for path in &others {
        assert_eq!(fs::read(path).unwrap(), b"of somebody else", "{path:?}");
    }
}
#[test]
fn nobody_writes_to_an_unfinished_file_of_somebody_else() {
    let sample = Sample::new();
    let scratch = sample.left_behind("numbers");
    let tell = [scratch.0.to_str().unwrap()];
    let out = again("a_process_whose_names_are_taken", &tell).output();
    assert!(out.as_ref().unwrap().status.success(), "{out:?}");
    assert_eq!(complete(&scratch.file()), sample.after());
    assert_eq!(complete(&backup_in(&scratch.0)), sample.after());
}
/// A stopped backup can leave part of a pack. The next one has other names and
/// does not write into it, since somebody can have it open.
#[test]
fn a_backup_leaves_the_packs_of_a_stopped_one_alone() {
    let sample = Sample::new();
    let scratch = Scratch::new("leftover");
    let repo = sample.publish(&scratch.file());
    let pack = repo.packs().unwrap().remove(0).path;
    let name = pack.file_name().unwrap().to_str().unwrap();
    let left = scratch.0.join(name.replace("graph", "copy"));
    fs::write(&left, "part of a pack").unwrap();
    let mut open = fs::File::open(&left).unwrap();
    let copy = repo.backup(&backup_in(&scratch.0)).unwrap();
    assert_eq!(check_all(&copy).unwrap(), sample.before());
    assert_eq!(io::read_to_string(&mut open).unwrap(), "part of a pack");
}

// ---- A full disk ----

/// The rest of a pack would keep a full disk full.
#[cfg(target_os = "macos")]
#[test]
fn a_pack_that_did_not_fit_leaves_no_file() {
    let disk = disk::Disk::new();
    let payload = vec![7; 1000];
    let body = Body::new("Op", 1, &[("payload", Value::Bytes(&payload))]).unwrap();
    let nodes: Vec<_> = (1..=1500)
        .map(|id| Edit::PutNode(id, body.clone()))
        .collect();
    let large = commit(&Store::new(), &[], &nodes).unwrap();
    let mut repo = Repository::create(&disk.path().join("graph"), Durability::System).unwrap();
    let filler = disk.fill(1_200_000);
    let refused = repo.publish_packed(MAIN, &large, &[]);
    assert_eq!(kind(refused), io::ErrorKind::StorageFull);
    assert_eq!(repo.unreferenced().unwrap(), Vec::<PathBuf>::new());
    fs::remove_file(filler).unwrap();
    // The disk may give the room back only a moment later.
    let start = std::time::Instant::now();
    while let Err(e) = repo.publish_packed(MAIN, &large, &[]) {
        assert_eq!(kind::<()>(Err(e)), io::ErrorKind::StorageFull);
        assert!(start.elapsed().as_secs() < 30, "no room again");
        assert_eq!(repo.unreferenced().unwrap(), Vec::<PathBuf>::new());
        thread::sleep(std::time::Duration::from_millis(100));
    }
}
