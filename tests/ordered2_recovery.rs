#![cfg(all(feature = "ordered2", feature = "sqlite"))]
//! Packed files, compaction and killed writers. This covers a stopped
//! process. It cannot show what a device keeps after power loss.
use knotrail::{ordered2::*, Pin};
use std::{
    env, fs,
    io::{BufRead, BufReader},
    path::{Path, PathBuf},
    process::{self, Command, Stdio},
    time::Duration,
};

const CHILD: &str = "KNOTRAIL_TEST_WRITER_DIR";
const MAIN: &str = "main";
const NODES: u64 = 200;
const LIMIT: usize = 1 << 20;
const COMPACT_EVERY: i64 = 5;

struct Scratch(PathBuf);
impl Scratch {
    fn new(name: &str) -> Self {
        let dir = env::temp_dir().join(format!("knotrail-{name}-{}", process::id()));
        fs::create_dir(&dir).unwrap();
        Self(dir)
    }
    fn file(&self) -> PathBuf {
        self.0.join("graph")
    }
}
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
fn put(id: u64, step: i64) -> Edit {
    Edit::PutNode(
        id,
        Body::new("Op", 1, &[("step", Value::Int(step))]).unwrap(),
    )
}
/// The number of revisions so far, stored in the graph itself.
fn step(store: &Store<'_>, tip: Pin) -> i64 {
    let node = Graph::open(store, tip).unwrap().get(1).unwrap();
    match node.record.get("step") {
        Some(Value::Int(step)) => step,
        other => panic!("{other:?}"),
    }
}
fn start(file: &Path) -> Pin {
    let edits: Vec<_> = (1..=NODES).map(|id| put(id, 0)).collect();
    let first = commit(&Store::new(), &[], &edits).unwrap();
    let mut repo = Repository::create(file, Durability::System).unwrap();
    repo.publish(MAIN, &first, &[]).unwrap()
}
/// Publish and compact until killed, reporting each acknowledged step.
fn write_forever(file: &Path) -> ! {
    let mut repo = Repository::open(file, Durability::System).unwrap();
    let mut store = repo.load_mapped(fs::read).unwrap();
    let mut tip = repo.head(MAIN).unwrap().unwrap();
    for n in step(&store, tip) + 1..=i64::MAX {
        let other = 2 + n as u64 % (NODES - 1);
        let next = commit(&store, &[tip], &[put(1, n), put(other, n)]).unwrap();
        tip = repo.publish(MAIN, &next, &[]).unwrap();
        println!("step {n}");
        next.admit(&mut store).unwrap();
        if n % COMPACT_EVERY == 0 {
            repo.compact(&store, &[], LIMIT).unwrap();
            store = repo.load_mapped(fs::read).unwrap();
        }
    }
    unreachable!()
}
#[test]
fn killed_writers_leave_a_complete_acknowledged_history() {
    if let Some(dir) = env::var_os(CHILD) {
        write_forever(&Path::new(&dir).join("graph"));
    }
    let scratch = Scratch::new("killed");
    let file = scratch.file();
    start(&file);
    let mut leftovers = 0;
    let mut acknowledged = 0;
    for round in 0..25u64 {
        let mut child = Command::new(env::current_exe().unwrap())
            .args([
                "--exact",
                "killed_writers_leave_a_complete_acknowledged_history",
            ])
            .arg("--nocapture")
            .env(CHILD, &scratch.0)
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let output = BufReader::new(child.stdout.take().unwrap());
        let steps = output.lines().map_while(Result::ok);
        let mut steps = steps.filter_map(|l| l.split_once("step ")?.1.parse().ok());
        // However long it takes to start, it is killed at work.
        let first = steps.next().unwrap();
        std::thread::sleep(Duration::from_millis(round * 7 % 45));
        child.kill().unwrap();
        acknowledged = steps.last().unwrap_or(first);
        child.wait().unwrap();

        let repo = Repository::open(&file, Durability::System).unwrap();
        let tip = repo.head(MAIN).unwrap().unwrap();
        for store in [repo.load(Verify::Now), repo.load_mapped(fs::read)] {
            let store = store.unwrap();
            let found = step(&store, tip);
            // A commit can land just before its acknowledgement is printed.
            assert!((acknowledged..=acknowledged + 1).contains(&found));
            assert_eq!(verify_history(&store, tip, LIMIT), Ok(found as usize + 1));
        }
        acknowledged = step(&repo.load(Verify::Now).unwrap(), tip);
        for path in repo.unreferenced().unwrap() {
            leftovers += 1;
            fs::remove_file(path).unwrap();
        }
    }
    assert!(
        acknowledged > 0 && leftovers > 0,
        "{acknowledged} {leftovers}"
    );
}
#[test]
fn compaction_keeps_identities_branches_and_later_publications() {
    let scratch = Scratch::new("compaction");
    let file = scratch.file();
    let first = start(&file);
    let mut repo = Repository::open(&file, Durability::Device).unwrap();
    repo.branch("side", MAIN).unwrap();
    let mut store = repo.load(Verify::Now).unwrap();
    let a = commit(&store, &[first], &[put(1, 1)]).unwrap();
    let b = commit(&store, &[first], &[put(2, 2)]).unwrap();
    repo.publish(MAIN, &a, &[]).unwrap();
    // The store must hold every head before anything can be dropped.
    assert!(repo.compact(&store, &[], LIMIT).is_err());
    assert!(repo.packs().unwrap().is_empty());
    repo.publish("side", &b, &[]).unwrap();
    let tips = [a.pin(), b.pin()];
    a.admit(&mut store).unwrap();
    b.admit(&mut store).unwrap();
    let expected = compact(&store, &tips, LIMIT).unwrap();

    // Leftovers of interrupted work are never read.
    let pack = repo.compact(&store, &[], LIMIT).unwrap();
    assert_eq!(fs::read(&pack.path).unwrap(), expected.bytes());
    assert_eq!(pack.pin, expected.pin());
    assert_eq!(repo.packs().unwrap(), std::slice::from_ref(&pack));
    assert!(repo.unreferenced().unwrap().is_empty());
    for rest in ["1-0.partial", &format!("{}.pack", "00".repeat(32))] {
        let copy: String = repo.copy()[..8]
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        let name = format!("graph.{copy}.{rest}");
        fs::write(scratch.0.join(name), b"torn").unwrap();
    }
    assert_eq!(repo.unreferenced().unwrap().len(), 2);

    let mut packed = repo.load_mapped(fs::read).unwrap();
    let c = commit(&packed, &[tips[0]], &[put(3, 3)]).unwrap();
    let direct = commit(&store, &[tips[0]], &[put(3, 3)]).unwrap();
    assert_eq!((c.pin(), c.segment()), (direct.pin(), direct.segment()));
    let tip = repo.publish(MAIN, &c, &[]).unwrap();
    c.admit(&mut packed).unwrap();
    for store in [&packed, &repo.load(Verify::Now).unwrap()] {
        assert_eq!(verify_history(store, tip, LIMIT), Ok(3));
        assert_eq!(verify_history(store, tips[1], LIMIT), Ok(2));
    }
    let next = repo.compact(&packed, &[], LIMIT).unwrap();
    assert!(repo.unreferenced().unwrap().contains(&pack.path));
    assert_eq!(repo.packs().unwrap(), std::slice::from_ref(&next));

    // A damaged pack is refused in either mode.
    let mut bytes = fs::read(&next.path).unwrap();
    bytes.pop();
    fs::write(&next.path, bytes).unwrap();
    assert!(repo.load(Verify::Now).is_err());
    assert!(repo.load_mapped(fs::read).is_err());
    assert!(repo.load(Verify::OnRead).is_err());
    assert!(Repository::open(&file, Durability::System).is_err());
}
#[test]
fn a_backup_is_complete_and_independent() {
    let scratch = Scratch::new("backup");
    let mut repo = Repository::create(&scratch.file(), Durability::Device).unwrap();
    let first = commit(&Store::new(), &[], &[put(1, 0), put(2, 0)]).unwrap();
    let base = repo.publish_packed(MAIN, &first, &[]).unwrap();
    let store = repo.load(Verify::Now).unwrap();
    let a = commit(&store, &[base], &[put(1, 1)]).unwrap();
    let tip = repo.publish(MAIN, &a, &[]).unwrap();
    let to = scratch.0.join("copy");
    let copy = repo.backup(&to).unwrap();
    assert!(repo.backup(&to).is_err(), "never overwrite a backup");
    let b = commit(&copy.load(Verify::Now).unwrap(), &[tip], &[put(2, 2)]).unwrap();
    repo.publish(MAIN, &b, &[]).unwrap();
    drop(repo);
    for path in fs::read_dir(&scratch.0).unwrap().map(|e| e.unwrap().path()) {
        if path
            .file_name()
            .unwrap()
            .to_str()
            .unwrap()
            .starts_with("graph")
        {
            fs::remove_file(path).unwrap();
        }
    }
    assert_eq!(copy.head(MAIN).unwrap(), Some(tip));
    let store = copy.load(Verify::Now).unwrap();
    assert_eq!(verify_history(&store, tip, LIMIT), Ok(2));
    // Losing the pack is detected, not silently shortened.
    fs::remove_file(&copy.packs().unwrap()[0].path).unwrap();
    assert!(copy.load(Verify::Now).is_err());
}
#[test]
fn a_packed_publication_equals_one_in_the_database() {
    let scratch = Scratch::new("packed");
    let mut repo = Repository::create(&scratch.file(), Durability::Device).unwrap();
    let edits: Vec<_> = (1..=NODES).map(|id| put(id, 0)).collect();
    let first = commit(&Store::new(), &[], &edits).unwrap();
    let tip = repo.publish_packed(MAIN, &first, &[]).unwrap();
    assert!(repo.publish_packed(MAIN, &first, &[]).is_err());
    assert_eq!(repo.packs().unwrap()[0].pin, first.segment().pin());
    let store = repo.load_mapped(fs::read).unwrap();
    assert_eq!(audit(&store, tip), Ok((NODES, 0)));
}
