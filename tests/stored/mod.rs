//! What the tests of storage share: a directory, a small history whose pins are
//! always the same, a check of everything that a repository holds, and copies of
//! the running test in a process of their own.
#![allow(dead_code)]
use knotrail::{ordered2::*, Pin};
use std::{
    collections::BTreeMap,
    env, fs, io,
    path::{Path, PathBuf},
    process::{self, Command, Stdio},
    sync::atomic::{AtomicU64, Ordering},
};

pub const MAIN: &str = "main";
pub const SIDE: &str = "side";
pub const LIMIT: usize = 1 << 20;
pub const NODES: u64 = 200;
/// Set to run many more seeds, steps and rounds.
const LONG: &str = "KNOTRAIL_LONG";
/// Tells a copy of a test what to do.
const CHILD: &str = "KNOTRAIL_TEST_CHILD";

pub type Heads = BTreeMap<String, Pin>;

pub struct Scratch(pub PathBuf);
impl Scratch {
    pub fn new(name: &str) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        loop {
            let n = NEXT.fetch_add(1, Ordering::Relaxed);
            let dir = env::temp_dir().join(format!("knotrail-{name}-{}-{n}", process::id()));
            match fs::create_dir(&dir) {
                Ok(()) => return Self(dir),
                // Left by a test that was killed, whose process had this number too.
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
                Err(e) => panic!("{}: {e}", dir.display()),
            }
        }
    }
    /// A new directory with the same files.
    pub fn copy(&self, name: &str) -> Self {
        let copy = Self::new(name);
        copy_files(&self.0, &copy.0);
        copy
    }
    pub fn file(&self) -> PathBuf {
        self.0.join("graph")
    }
}
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
/// Without the index of the log, which belongs to running processes.
pub fn copy_files(from: &Path, to: &Path) {
    for path in fs::read_dir(from).unwrap().map(|e| e.unwrap().path()) {
        let name = path.file_name().unwrap();
        if !name.to_str().unwrap().ends_with("-shm") {
            fs::copy(&path, to.join(name)).unwrap();
        }
    }
}
/// How much to do: a little each time, and a lot when asked.
pub fn amount(short: u64, long: u64) -> u64 {
    match env::var_os(LONG) {
        Some(_) => long,
        None => short,
    }
}
/// What the parent told this process, or None in the parent.
pub fn told() -> Option<Vec<String>> {
    let told = env::var(CHILD).ok()?;
    Some(told.split('\n').map(String::from).collect())
}
/// This test again, in a process of its own.
pub fn again(test: &str, tell: &[&str]) -> Command {
    let mut command = Command::new(env::current_exe().unwrap());
    command
        .args(["--exact", test, "--nocapture"])
        .env(CHILD, tell.join("\n"))
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    command
}
pub fn put(id: u64, value: i64) -> Edit {
    let body = Body::new("Op", 1, &[("value", Value::Int(value))]);
    Edit::PutNode(id, body.unwrap())
}
pub fn quick(file: &Path) -> Result<Repository, Failure> {
    Repository::open(file, Durability::System)
}
pub fn heads(repo: &Repository) -> Heads {
    repo.branches().unwrap().into_iter().collect()
}
/// Read the history of every branch from the files alone, in both ways.
pub fn check_all(repo: &Repository) -> Result<Heads, Failure> {
    let heads: Heads = repo.branches()?.into_iter().collect();
    for store in [repo.load(Verify::Now)?, repo.load_mapped(fs::read)?] {
        for tip in heads.values() {
            verify_history(&store, *tip, LIMIT)?;
        }
    }
    Ok(heads)
}
pub fn complete(file: &Path) -> Heads {
    check_all(&quick(file).unwrap()).unwrap()
}

/// What can be interrupted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Work {
    Publish,
    PublishPacked,
    Compact,
    Backup,
    /// Of a session, in a file of its own.
    Save,
    /// A compaction into the dense form.
    #[cfg(feature = "dense")]
    CompactDense,
    /// Both indexes dropped from such a form, and built again.
    #[cfg(feature = "dense")]
    Reindex,
}
impl Work {
    pub const ALL: &[Work] = &[
        Work::Publish,
        Work::PublishPacked,
        Work::Compact,
        Work::Backup,
        Work::Save,
        #[cfg(feature = "dense")]
        Work::CompactDense,
        #[cfg(feature = "dense")]
        Work::Reindex,
    ];
    pub fn of_repository() -> impl Iterator<Item = Work> {
        Self::ALL.iter().copied().filter(|work| *work != Work::Save)
    }
    /// Whether anybody can see afterwards that it took effect.
    pub fn shows(self) -> bool {
        matches!(self, Work::Publish | Work::PublishPacked | Work::Save)
    }
}
#[cfg(feature = "dense")]
pub fn reindex(repo: &mut Repository, store: &Store<'_>) -> Result<(), Failure> {
    repo.compact_dense(store, &[], LIMIT)?;
    for derived in Derived::ALL {
        repo.drop_index(derived)?;
    }
    for derived in Derived::ALL {
        repo.build_index(derived, LIMIT)?;
    }
    Ok(())
}
pub fn backup_in(dir: &Path) -> PathBuf {
    dir.join("copy")
}

/// A pack, two branches with a revision each, and one more commit that is
/// prepared and not published.
pub struct Sample {
    pub store: Store<'static>,
    pub first: Commit,
    pub main: Commit,
    pub side: Commit,
    pub next: Commit,
}
impl Sample {
    pub fn new() -> Self {
        let mut store = Store::new();
        let nodes: Vec<_> = (1..=NODES).map(|id| put(id, 0)).collect();
        let first = commit(&store, &[], &nodes).unwrap();
        let base = first.clone().admit(&mut store).unwrap();
        let main = commit(&store, &[base], &[put(1, 1)]).unwrap();
        let side = commit(&store, &[base], &[put(150, 2)]).unwrap();
        let tip = main.clone().admit(&mut store).unwrap();
        side.clone().admit(&mut store).unwrap();
        let next = commit(&store, &[tip], &[put(70, 3)]).unwrap();
        Self {
            store,
            first,
            main,
            side,
            next,
        }
    }
    pub fn before(&self) -> Heads {
        let heads = [(MAIN, self.main.pin()), (SIDE, self.side.pin())];
        heads.map(|(name, tip)| (name.into(), tip)).into()
    }
    pub fn after(&self) -> Heads {
        let mut heads = self.before();
        heads.insert(MAIN.into(), self.next.pin());
        heads
    }
    pub fn act(&self, repo: &mut Repository, work: Work, dir: &Path) -> Result<(), Failure> {
        match work {
            Work::Publish => _ = repo.publish(MAIN, &self.next, &[])?,
            Work::PublishPacked => _ = repo.publish_packed(MAIN, &self.next, &[])?,
            Work::Compact => _ = repo.compact(&self.store, &[], LIMIT)?,
            #[cfg(feature = "dense")]
            Work::CompactDense => _ = repo.compact_dense(&self.store, &[], LIMIT)?,
            #[cfg(feature = "dense")]
            Work::Reindex => reindex(repo, &self.store)?,
            Work::Backup => _ = repo.backup(&backup_in(dir))?,
            Work::Save => unreachable!("it has a file of its own"),
        }
        Ok(())
    }
    /// Open, work and close.
    pub fn work(&self, work: Work, dir: &Path) -> Result<(), Failure> {
        self.act(
            &mut Repository::open(&dir.join("graph"), Durability::Device)?,
            work,
            dir,
        )
    }
    /// Everything that was there before is there and complete. Returns whether
    /// the work took effect, as far as that shows.
    pub fn check(&self, dir: &Path) -> bool {
        let heads = complete(&dir.join("graph"));
        let is_after = heads == self.after();
        assert!(is_after || heads == self.before(), "{heads:?}");
        is_after
    }
    /// The same again, by somebody who first looks how far it came.
    pub fn retry(&self, work: Work, dir: &Path, is_after: bool) {
        let copy = backup_in(dir);
        if !is_after && !(work == Work::Backup && copy.exists()) {
            self.work(work, dir).unwrap();
        }
        if work == Work::Backup {
            assert_eq!(complete(&copy), self.before());
        }
        assert_eq!(self.check(dir), work.shows());
    }
    pub fn publish(&self, file: &Path) -> Repository {
        let mut repo = Repository::create(file, Durability::System).unwrap();
        repo.publish_packed(MAIN, &self.first, &[]).unwrap();
        repo.branch(SIDE, MAIN).unwrap();
        repo.publish(MAIN, &self.main, &[]).unwrap();
        repo.publish(SIDE, &self.side, &[]).unwrap();
        repo
    }
    /// The files as a stopped process leaves them, with all revisions still in
    /// the log.
    pub fn left_behind(&self, name: &str) -> Scratch {
        let live = Scratch::new(name);
        let repo = self.publish(&live.file());
        let left = live.copy(name);
        assert!(left.0.join("graph-wal").exists());
        drop(repo);
        left
    }
}
/// The name of a file that lies beside a repository and belongs to it.
pub fn named(repo: &Repository, rest: &str) -> String {
    let copy: String = repo.copy()[..8]
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    format!("graph.{copy}.{rest}")
}
pub fn is_missing(failure: &Failure) -> bool {
    matches!(failure, Failure::Io(e) if e.kind() == io::ErrorKind::NotFound)
}
