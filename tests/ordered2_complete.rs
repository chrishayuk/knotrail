#![cfg(all(feature = "ordered2", feature = "sqlite"))]
//! Whatever was published can be read again by somebody who has nothing but the
//! repository, however the store in memory that prepared it was filled.
use knotrail::{
    ordered2::*,
    snapshot::{Error, Pin},
};
use std::{
    env, fs,
    path::{Path, PathBuf},
    process::{self, Command},
};

const CHILD: &str = "KNOTRAIL_TEST_READER_FILE";
const MAIN: &str = "main";
const SIDE: &str = "side";
const LIMIT: usize = 1 << 20;

struct Scratch(PathBuf);
impl Scratch {
    fn new(name: &str) -> Self {
        let dir = env::temp_dir().join(format!("knotrail-{name}-{}", process::id()));
        fs::create_dir(&dir).unwrap();
        Self(dir)
    }
    fn repository(&self) -> Repository {
        Repository::create(&self.0.join("graph"), Durability::System).unwrap()
    }
}
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
fn put(id: u64, value: i64) -> Edit {
    let body = Body::new("Op", 1, &[("value", Value::Int(value))]);
    Edit::PutNode(id, body.unwrap())
}
fn nodes(count: u64) -> Vec<Edit> {
    (1..=count).map(|id| put(id, 0)).collect()
}
/// Read all of every branch from the files alone, then pack it and read again.
fn read_and_pack(repo: &mut Repository) {
    let read = |repo: &Repository| {
        for store in [repo.load(Verify::Now), repo.load_mapped(fs::read)] {
            let store = store.unwrap();
            for (branch, tip) in repo.branches().unwrap() {
                let found = verify_history(&store, tip, LIMIT);
                assert!(found.is_ok(), "{branch}: {found:?}");
            }
        }
    };
    read(repo);
    let store = repo.load(Verify::Now).unwrap();
    repo.compact(&store, LIMIT).unwrap();
    read(repo);
}
/// The same in a process that never saw the store.
fn read_elsewhere(scratch: &Scratch) {
    let status = Command::new(env::current_exe().unwrap())
        .args(["--exact", "a_reader_that_only_has_the_files"])
        .env(CHILD, &scratch.0)
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&status.stdout);
    assert!(status.status.success(), "{said}");
}
#[test]
fn a_reader_that_only_has_the_files() {
    let Some(dir) = env::var_os(CHILD) else {
        return;
    };
    // On a copy, so that the writer goes on with what it had.
    let dir = Path::new(&dir);
    let to = dir.join("copy");
    let file = dir.join("graph");
    let repo = Repository::open(&file, Durability::System).unwrap();
    let mut copy = repo.backup(&to).unwrap();
    read_and_pack(&mut copy);
    drop(copy);
    for path in fs::read_dir(dir).unwrap().map(|e| e.unwrap().path()) {
        let name = path.file_name().unwrap().to_str().unwrap();
        if name.starts_with("copy") {
            fs::remove_file(path).unwrap();
        }
    }
}
#[test]
fn a_change_does_not_rest_on_a_trial_that_was_dropped() {
    let scratch = Scratch::new("trial");
    let mut repo = scratch.repository();
    let first = commit(&Store::new(), &[], &nodes(500)).unwrap();
    let head = repo.publish(MAIN, &first, &[]).unwrap();
    let mut store = repo.load(Verify::Now).unwrap();
    let trial = commit(&store, &[head], &[put(9000, 1)]).unwrap();
    trial.admit(&mut store).unwrap();
    // It shares the new chunk with the trial.
    let real = commit(&store, &[head], &[put(9000, 1), put(1, 5)]).unwrap();
    repo.publish(MAIN, &real, &[]).unwrap();
    read_elsewhere(&scratch);
}
#[test]
fn a_commit_that_was_prepared_twice_is_published_whole() {
    for is_packed in [false, true] {
        let scratch = Scratch::new(if is_packed { "twice-packed" } else { "twice" });
        let mut repo = scratch.repository();
        let first = commit(&Store::new(), &[], &nodes(500)).unwrap();
        let head = repo.publish(MAIN, &first, &[]).unwrap();
        let mut store = repo.load(Verify::Now).unwrap();
        let prepare = |store: &Store<'_>| commit(store, &[head], &[put(1, 5)]).unwrap();
        prepare(&store).admit(&mut store).unwrap();
        let again = prepare(&store);
        match is_packed {
            true => repo.publish_packed(MAIN, &again, &[]),
            false => repo.publish(MAIN, &again, &[]),
        }
        .unwrap();
        read_elsewhere(&scratch);
    }
}
#[test]
fn a_store_from_elsewhere_lends_nothing_that_is_not_published() {
    let first = commit(&Store::new(), &[], &nodes(500)).unwrap();
    let segment = first.segment();
    for is_mounted in [false, true] {
        let scratch = Scratch::new(if is_mounted { "mounted" } else { "attached" });
        let mut repo = scratch.repository();
        let mut store = Store::new();
        let bytes = segment.bytes().to_vec();
        match is_mounted {
            true => store.mount(bytes),
            false => store.attach(bytes, segment.pin(), Verify::Now),
        }
        .unwrap();
        // All of it is in the store, and none in the repository.
        let same = commit(&store, &[], &nodes(500)).unwrap();
        repo.publish(MAIN, &same, &[]).unwrap();
        read_elsewhere(&scratch);
    }
}
/// Compaction keeps what commits need. If a segment had more, a store that is
/// older than the compaction would take the rest for published.
#[test]
fn a_segment_holds_nothing_that_its_commit_does_not_need() {
    let mut store = Store::new();
    let first = commit(&store, &[], &nodes(3000)).unwrap();
    let mut tips = vec![first.admit(&mut store).unwrap()];
    // Down to nothing, so that the trees lose all their levels.
    for left in [1500, 700, 300, 120, 60, 30, 9, 1, 0] {
        for start in [tips[0], *tips.last().unwrap()] {
            let count = Graph::open(&store, start).unwrap().nodes().unwrap().len() as u64;
            let gone = (left + 1..=count).map(Edit::RemoveNode).collect::<Vec<_>>();
            let smaller = commit(&store, &[start], &gone).unwrap();
            tips.push(smaller.admit(&mut store).unwrap());
            let needed = compact(&store, &tips, LIMIT).unwrap();
            let mut only = Store::new();
            only.attach(needed.bytes().to_vec(), needed.pin(), Verify::Now)
                .unwrap();
            assert_eq!(store.size().0, only.size().0, "{left}");
            assert!(verify_history(&store, tips[tips.len() - 1], LIMIT).is_ok());
        }
    }
}
#[test]
fn a_merge_needs_all_its_parents_published() {
    let scratch = Scratch::new("parents");
    let mut repo = scratch.repository();
    let first = commit(&Store::new(), &[], &nodes(500)).unwrap();
    let head = repo.publish(MAIN, &first, &[]).unwrap();
    repo.branch(SIDE, MAIN).unwrap();
    let mut store = repo.load(Verify::Now).unwrap();
    let ours = commit(&store, &[head], &[put(1, 1)]).unwrap();
    let theirs = commit(&store, &[head], &[put(400, 2)]).unwrap();
    repo.publish(MAIN, &ours, &[]).unwrap();
    let tips = [ours.pin(), theirs.pin()];
    ours.admit(&mut store).unwrap();
    theirs.clone().admit(&mut store).unwrap();
    let Merged::Clean(merged) = merge(&store, tips[0], tips[1], LIMIT).unwrap() else {
        panic!("they change different nodes");
    };
    for refused in [
        repo.publish(MAIN, &merged, &[]),
        repo.publish_packed(MAIN, &merged, &[]),
    ] {
        assert!(matches!(refused, Err(Failure::Graph(Error::Missing))));
    }
    assert_eq!(repo.head(MAIN).unwrap(), Some(tips[0]));
    read_elsewhere(&scratch);
    repo.publish(SIDE, &theirs, &[]).unwrap();
    repo.publish(MAIN, &merged, &[]).unwrap();
    read_elsewhere(&scratch);
}
/// Two branches, trials that are kept in memory, merges, reverts, and stores
/// that are older than the last compaction.
#[test]
fn any_mix_of_trials_and_publications_can_be_read_elsewhere() {
    let (mut shared, mut merges, mut stale) = (0, 0, 0);
    for seed in 0..12u64 {
        let scratch = Scratch::new(&format!("mix{seed}"));
        let mut repo = scratch.repository();
        let mut x = seed + 1;
        let mut below = |n: u64| {
            x = x
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (x >> 33) % n
        };
        let first = commit(&Store::new(), &[], &nodes(300)).unwrap();
        repo.publish(MAIN, &first, &[]).unwrap();
        repo.branch(SIDE, MAIN).unwrap();
        let mut store = repo.load(Verify::Now).unwrap();
        let mut is_old = false;
        for _ in 0..40 {
            let (branch, other) = match below(2) {
                0 => (MAIN, SIDE),
                _ => (SIDE, MAIN),
            };
            let head: Pin = repo.head(branch).unwrap().unwrap();
            // Few ids and values, so that chunks come up again and again. A
            // graph that grows and shrinks changes the height of its trees.
            let mut edits = vec![];
            for _ in 0..=below(3) {
                edits.push(put(1 + 40 * below(8), below(3) as i64));
            }
            if below(4) == 0 {
                let graph = Graph::open(&store, head).unwrap();
                let far = 1000..1000 + 600;
                edits = match graph.get(1000).is_ok() {
                    true => far.map(Edit::RemoveNode).collect(),
                    false => far.map(|id| put(id, 0)).collect(),
                };
            }
            let next = match below(6) {
                0 => {
                    let theirs = repo.head(other).unwrap().unwrap();
                    match merge(&store, head, theirs, LIMIT) {
                        Ok(Merged::Clean(merged)) => {
                            merges += 1;
                            merged
                        }
                        _ => continue,
                    }
                }
                1 => match revert(&store, head, head, LIMIT) {
                    Ok(Merged::Clean(reverted)) => reverted,
                    _ => continue,
                },
                _ => commit(&store, &[head], &edits).unwrap(),
            };
            let is_trial = below(3) == 0;
            if !is_trial {
                let published = match below(4) {
                    0 => repo.publish_packed(branch, &next, &[]),
                    _ => repo.publish(branch, &next, &[]),
                };
                published.unwrap();
                shared += usize::from(next.segment().bytes().len() < 200);
                stale += usize::from(is_old);
            }
            next.admit(&mut store).unwrap();
            match below(12) {
                0 => {
                    repo.compact(&store, LIMIT).unwrap();
                    is_old = true;
                }
                1 => {
                    store = repo.load_mapped(fs::read).unwrap();
                    is_old = false;
                }
                _ => {}
            }
            let store = repo.load(Verify::OnRead).unwrap();
            for (_, tip) in repo.branches().unwrap() {
                audit(&store, tip).unwrap();
            }
        }
        read_elsewhere(&scratch);
        read_and_pack(&mut repo);
    }
    println!("shared {shared} merges {merges} stale {stale}");
    assert!(
        shared > 5 && merges > 5 && stale > 20,
        "{shared} {merges} {stale}"
    );
}
