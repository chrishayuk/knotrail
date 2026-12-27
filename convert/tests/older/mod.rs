//! Files that older versions wrote, and what the converter makes of them.
#![allow(dead_code)]
use knotrail::ordered2::{verify_history, Repository, Verify};
use rusqlite::Connection;
use serde_json::Value;
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
};

pub const BIN: &str = env!("CARGO_BIN_EXE_knotrail-convert");
const LIMIT: usize = 99;

/// A database, its only pack and the name of that.
pub type Old = (&'static [u8], &'static [u8], &'static str);
/// A pack, and two segments in the database. No notes yet.
pub const V042: Old = (
    include_bytes!("../../../tests/data/published-0.4.2.db"),
    include_bytes!("../../../tests/data/published-0.4.2.pack"),
    "03041ff5326826f382bf52cd8ffebccc77b08926e7dfe85bd3463e51547976a0",
);
/// A pack, two branches, a merge of them and two notes.
pub const V080: Old = (
    include_bytes!("../data/repository-0.8.0.db"),
    include_bytes!("../data/repository-0.8.0.pack"),
    "149366ac25cb4379524f8abaf2a67be0a513abd139cdc8536fdc49f10dcb7c75",
);
/// Written by v0.7.7 and then killed: a journal with two revisions, and a
/// repository that was opened through a link. Of its three commits, the last of
/// each branch is only in the log.
pub const BOTH: Old = (
    include_bytes!("../data/both-0.7.7.db"),
    include_bytes!("../data/both-0.7.7.pack"),
    "8de61cbfd3286c79ac57397c2affa653e6e866fbbe2d6d56ab59b68b3e92450f",
);
pub const BOTH_LOG: &[u8] = include_bytes!("../data/both-0.7.7.log");

pub struct Home(pub PathBuf);
impl Drop for Home {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
type Files = BTreeMap<String, Vec<u8>>;
impl Home {
    pub fn new(test: &str, old: Old) -> Self {
        Self::named(test, old, "old")
    }
    /// With a pack that has this name in front.
    pub fn named(test: &str, (db, pack, pin): Old, name: &str) -> Self {
        let dir = format!("knotrail-older-{test}-{}", std::process::id());
        let home = std::env::temp_dir().join(dir);
        fs::create_dir(&home).unwrap();
        fs::write(home.join("old"), db).unwrap();
        fs::write(home.join(format!("{name}.{pin}.pack")), pack).unwrap();
        Self(home)
    }
    /// As the killed process left it, with the link. SQLite makes the index again
    /// if nobody has the file open, whatever is in it.
    #[cfg(unix)]
    pub fn both(test: &str) -> Self {
        let home = Self::named(test, BOTH, "ln");
        std::os::unix::fs::symlink("old", home.path("ln")).unwrap();
        fs::write(home.0.join("old-wal"), BOTH_LOG).unwrap();
        fs::write(home.0.join("old-shm"), [0; 1 << 15]).unwrap();
        home
    }
    pub fn path(&self, name: impl AsRef<Path>) -> PathBuf {
        self.0.join(name)
    }
    /// Everything here, and what is in directories, as far as it can be read.
    fn files(&self) -> Files {
        let mut files = Files::new();
        let mut todo = vec![self.0.clone()];
        while let Some(dir) = todo.pop() {
            for path in fs::read_dir(dir).unwrap().map(|file| file.unwrap().path()) {
                let name = path.strip_prefix(&self.0).unwrap().to_str().unwrap().into();
                if fs::symlink_metadata(&path).unwrap().is_dir() {
                    todo.push(path);
                } else if path.is_file() {
                    files.insert(name, fs::read(path).unwrap());
                }
            }
        }
        files
    }
    pub fn change(&self, sql: &str) {
        let db = Connection::open(self.path("old")).unwrap();
        db.execute_batch(sql).unwrap();
    }
    pub fn command(&self, args: &[&str]) -> Command {
        let mut command = Command::new(BIN);
        command.current_dir(&self.0).args(args);
        command
    }
    pub fn run(&self, args: &[&str]) -> Output {
        self.command(args).output().unwrap()
    }
    pub fn convert(&self) -> Value {
        self.converts(&["old", "new"])
    }
    /// Convert, and see that the old files are as they were and that nothing is
    /// left over.
    pub fn converts(&self, args: &[&str]) -> Value {
        let before = self.files();
        let out = self.run(args);
        let said = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "{said}");
        let mut after = self.files();
        let to = args.iter().rfind(|arg| arg.len() < 64).unwrap();
        after.retain(|name, _| before.contains_key(name) || name != to && !is_pack_of(name, to));
        assert!(after == before, "{:?}", after.keys());
        serde_json::from_slice(&out.stdout).unwrap()
    }
    pub fn refuses(&self, reason: &str) {
        self.refused(&["old", "new"], reason);
    }
    /// Refused, and nothing is there that was not before.
    pub fn refused(&self, args: &[&str], reason: &str) {
        let before = self.files();
        let out = self.run(args);
        let said = String::from_utf8_lossy(&out.stderr);
        assert!(!out.status.success() && said.contains(reason), "{said}");
        assert!(self.files() == before, "{:?}", self.files().keys());
    }
}
fn is_pack_of(name: &str, database: &str) -> bool {
    name.starts_with(&format!("{database}.")) && name.ends_with(".pack")
}
/// Every branch and its commits, all of them audited. A reader is enough.
pub fn heads(file: &Path) -> Vec<(String, String, u64)> {
    let repository = Repository::look(file, |repository| {
        let store = repository.load(Verify::Now)?;
        repository.check_heads(&store, LIMIT)?;
        let mut heads = vec![];
        for (branch, tip) in repository.branches()? {
            let commits = verify_history(&store, tip, LIMIT)? as u64;
            heads.push((branch, knotrail_cli::hex(tip), commits));
        }
        Ok(heads)
    });
    repository.unwrap()
}
/// What the old tables name, asked without the converter.
fn old_heads(home: &Home) -> Vec<(String, String)> {
    let db = Connection::open(home.path("old")).unwrap();
    let sql = "SELECT branch,lower(hex(tip)) FROM ordered2_head ORDER BY branch";
    let mut rows = db.prepare(sql).unwrap();
    let rows = rows.query_map([], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
    rows.map(|row| row.unwrap()).collect()
}
pub fn same_heads(home: &Home, commits: &[u64]) {
    let new = heads(&home.path("new"));
    let counts: Vec<u64> = new.iter().map(|head| head.2).collect();
    assert_eq!(counts, commits);
    let new: Vec<_> = new.into_iter().map(|(name, tip, _)| (name, tip)).collect();
    assert_eq!(new, old_heads(home));
}
