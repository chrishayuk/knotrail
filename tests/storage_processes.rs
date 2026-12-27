#![cfg(all(feature = "ordered2", feature = "sqlite"))]
//! Several processes work on one repository at the same time.
mod stored;

use knotrail::{ordered2::*, snapshot::Error, snapshot::Pin};
use std::{
    collections::BTreeSet,
    fs,
    io::{BufRead, BufReader, Read},
    path::Path,
    process::{Child, ChildStdout},
    thread,
    time::{Duration, Instant},
};
use stored::*;

const PUBLISHERS: u64 = 2;
/// Of the nodes that count what each publisher did.
const COUNTERS: u64 = 1000;
const PUBLISHED: &str = "published ";
const WORKER: &str = "a_process_among_others";
/// Files that say what has happened, for the publishers to go on until then.
const LATE: &str = "late";
const PACKED: &str = "packed";
const ENOUGH_PACKS: u64 = 2;

/// Something lost can look like something that is not there yet.
const PATIENCE: Duration = Duration::from_secs(30);

/// On a busy machine a turn can take longer than SQLite waits. The call was
/// refused, so it can be made again.
fn is_busy(e: &Failure) -> bool {
    let Failure::Database(e) = e else {
        return false;
    };
    e.sqlite_error_code() == Some(rusqlite::ErrorCode::DatabaseBusy)
}
/// A pack that a compaction replaced can be gone before it is read.
fn load(repo: &Repository) -> Store<'static> {
    let start = Instant::now();
    loop {
        assert!(start.elapsed() < PATIENCE, "a pack stays away");
        match repo.load_mapped(fs::read) {
            Ok(store) => return store,
            Err(e) if is_missing(&e) || is_busy(&e) => {}
            Err(e) => panic!("{e:?}"),
        }
    }
}
/// Publish at least so many times to the same branch as others, saying so each
/// time, and go on until one publisher came late and there were some packs.
/// Otherwise a fast one could end before anybody was in its way.
fn publish(repo: &mut Repository, dir: &Path, who: u64, times: u64) {
    let (mut late, mut n) = (0, 0);
    let is_there = |name| dir.join(name).exists();
    let begun = Instant::now();
    while n < times || !(is_there(LATE) && is_there(PACKED)) {
        assert!(
            n < times || begun.elapsed() < 10 * PATIENCE,
            "nobody came in the way"
        );
        n += 1;
        let start = Instant::now();
        loop {
            assert!(start.elapsed() < PATIENCE, "the head cannot be read");
            let store = load(repo);
            let head = repo.head(MAIN).unwrap().unwrap();
            let edits = [put(COUNTERS + who, n as i64), put(1 + n % NODES, n as i64)];
            let next = match commit(&store, &[head], &edits) {
                Ok(next) => next,
                // Somebody published after the store was read.
                Err(Error::Missing) => continue,
                Err(e) => panic!("{e:?}"),
            };
            match repo.publish(MAIN, &next, &[]) {
                Ok(pin) => {
                    let pin: String = pin.iter().map(|b| format!("{b:02x}")).collect();
                    println!("{PUBLISHED}{pin}");
                    break;
                }
                Err(Failure::Graph(Error::Stale)) => {
                    late += 1;
                    fs::write(dir.join(LATE), "").unwrap();
                }
                Err(e) if is_busy(&e) => {}
                Err(e) => panic!("{e:?}"),
            }
        }
    }
    println!("late {late}");
}
/// Pack until told to stop, and delete what is no longer named. The publishers
/// make no packs, so nobody else is packing.
fn pack(repo: &mut Repository, dir: &Path) {
    let mut packed = 0;
    while !dir.join("stop").exists() {
        let store = load(repo);
        match repo.compact(&store, LIMIT) {
            Ok(_) => {
                packed += 1;
                if packed == ENOUGH_PACKS {
                    fs::write(dir.join(PACKED), "").unwrap();
                }
            }
            // Somebody published after the store was read.
            Err(Failure::Graph(Error::Missing)) => {}
            Err(e) if is_busy(&e) => {}
            Err(e) => panic!("{e:?}"),
        }
        for path in repo.unreferenced().unwrap() {
            fs::remove_file(path).unwrap();
        }
    }
    println!("packed {packed}");
}
#[test]
fn a_process_among_others() {
    let Some(told) = told() else { return };
    let dir = Path::new(&told[0]);
    let mut repo = quick(&dir.join("graph")).unwrap();
    match &told[1][..] {
        "pack" => pack(&mut repo, dir),
        who => publish(
            &mut repo,
            dir,
            who.parse().unwrap(),
            told[2].parse().unwrap(),
        ),
    }
}
struct Worker {
    child: Child,
    said: Option<BufReader<ChildStdout>>,
}
impl Worker {
    fn start(dir: &Path, role: &str, times: u64) -> Self {
        let tell = [dir.to_str().unwrap(), role, &times.to_string()];
        let mut child = again(WORKER, &tell).spawn().unwrap();
        let said = child.stdout.take().map(BufReader::new);
        Self { child, said }
    }
    /// All that it says until it ends well.
    fn finish(mut self) -> Vec<String> {
        let said = self.said.take().unwrap();
        let lines = said.lines().map(Result::unwrap).collect();
        let mut wrong = String::new();
        let mut errors = self.child.stderr.take().unwrap();
        errors.read_to_string(&mut wrong).unwrap();
        assert!(self.child.wait().unwrap().success(), "{wrong}");
        lines
    }
}
/// None goes on alone when the test ends early.
impl Drop for Worker {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
fn number_after(lines: &[String], word: &str) -> u64 {
    let found = lines
        .iter()
        .find_map(|l| l.split_once(word)?.1.parse().ok());
    found.unwrap()
}
#[test]
fn no_reported_publication_is_lost_among_processes() {
    let times = amount(60, 1500);
    let scratch = Scratch::new("processes");
    drop(Sample::new().publish(&scratch.file()));
    let before = verify(&scratch);
    let packer = Worker::start(&scratch.0, "pack", 0);
    let publishers: Vec<_> = (0..PUBLISHERS)
        .map(|who| Worker::start(&scratch.0, &who.to_string(), times))
        .collect();
    // All are read at once. One that nobody reads stops at a full pipe, and the
    // others would wait for it to come in their way.
    let said: Vec<_> = publishers
        .into_iter()
        .map(|publisher| thread::spawn(|| publisher.finish()))
        .collect();
    let said: Vec<_> = said.into_iter().map(|said| said.join().unwrap()).collect();
    fs::write(scratch.0.join("stop"), "").unwrap();
    let packed = number_after(&packer.finish(), "packed ");
    let late: u64 = said.iter().map(|lines| number_after(lines, "late ")).sum();

    let after = verify(&scratch);
    let pins = said.iter().flatten();
    let pins = pins.filter_map(|l| Some(l.split_once(PUBLISHED)?.1.to_string()));
    let pins: BTreeSet<String> = pins.collect();
    let each = said.iter().map(|lines| {
        let published = lines.iter().filter(|l| l.contains(PUBLISHED));
        published.count() as u64
    });
    let each: Vec<u64> = each.collect();
    assert!(each.iter().all(|count| *count >= times));
    assert_eq!(pins.len() as u64, each.iter().sum::<u64>());
    assert!(pins.is_subset(&after));
    // And nothing that nobody reported.
    assert_eq!(after.len(), before.len() + pins.len());
    let repo = quick(&scratch.file()).unwrap();
    let store = repo.load(Verify::Now).unwrap();
    let graph = Graph::open(&store, repo.head(MAIN).unwrap().unwrap()).unwrap();
    for (who, count) in (0..).zip(each) {
        let node = graph.get(COUNTERS + who).unwrap();
        assert_eq!(node.record.get("value"), Some(Value::Int(count as i64)));
    }
    println!(
        "{} publications, {late} came late, {packed} packs",
        pins.len()
    );
    assert!(late > 0 && packed >= ENOUGH_PACKS, "{late} {packed}");
}
/// Check everything and name each commit of the main branch.
fn verify(scratch: &Scratch) -> BTreeSet<String> {
    let heads = complete(&scratch.file());
    let repo = quick(&scratch.file()).unwrap();
    let store = repo.load(Verify::Now).unwrap();
    let (mut found, mut todo): (BTreeSet<Pin>, _) = (BTreeSet::new(), vec![heads[MAIN]]);
    while let Some(pin) = todo.pop() {
        if found.insert(pin) {
            todo.extend(Graph::open(&store, pin).unwrap().parents().unwrap());
        }
    }
    let hex = |pin: Pin| pin.iter().map(|b| format!("{b:02x}")).collect();
    found.into_iter().map(hex).collect()
}

/// Closing any handle on a file ends all locks that the process has on it. Then
/// another program with an older SQLite removes the log in use when it closes.
#[cfg(unix)]
#[test]
fn looking_leaves_the_locks_of_a_writer_alone() {
    use std::os::fd::AsRawFd;
    /// Where SQLite puts the lock that everybody has who uses a file.
    const SHARED: (i64, i64) = (0x4000_0002, 510);
    const HELD: &str = "held";
    const TEST: &str = "looking_leaves_the_locks_of_a_writer_alone";
    if let Some(told) = told() {
        let file = fs::File::options().read(true).write(true).open(&told[0]);
        let file = file.unwrap();
        // SAFETY: all zeroes is a valid value, and it outlives the call.
        let lock = unsafe {
            let mut lock: libc::flock = std::mem::zeroed();
            lock.l_type = libc::F_WRLCK as _;
            lock.l_whence = libc::SEEK_SET as _;
            (lock.l_start, lock.l_len) = SHARED;
            assert_eq!(libc::fcntl(file.as_raw_fd(), libc::F_GETLK, &mut lock), 0);
            lock
        };
        if lock.l_type != libc::F_UNLCK as libc::c_short {
            println!("{HELD}");
        }
        return;
    }
    let sample = Sample::new();
    let dir = Scratch::new("look-own");
    drop(sample.publish(&dir.file()));
    let is_held = || {
        let out = again(TEST, &[dir.file().to_str().unwrap()])
            .output()
            .unwrap();
        assert!(out.status.success());
        String::from_utf8(out.stdout).unwrap().contains(HELD)
    };
    assert!(!is_held());
    let mut writer = quick(&dir.file()).unwrap();
    assert!(is_held());
    // Before and after there is something in the log.
    assert_eq!(
        Repository::look(&dir.file(), check_all).unwrap(),
        sample.before()
    );
    assert!(is_held());
    writer.publish(MAIN, &sample.next, &[]).unwrap();
    assert_eq!(
        Repository::look(&dir.file(), check_all).unwrap(),
        sample.after()
    );
    assert!(is_held());
}
