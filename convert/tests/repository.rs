//! Repositories that older versions wrote, against what the converter makes of
//! them. The one of v0.8.0 was written with the released crate.
use knotrail::ordered2::{verify_history, Repository, Verify};
use rusqlite::Connection;
use serde_json::{json, Value};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
};

const BIN: &str = env!("CARGO_BIN_EXE_knotrail-convert");
const LIMIT: usize = 99;
/// A pack, and two segments in the database. No notes yet.
const V042: (&[u8], &[u8], &str) = (
    include_bytes!("../../tests/data/published-0.4.2.db"),
    include_bytes!("../../tests/data/published-0.4.2.pack"),
    "03041ff5326826f382bf52cd8ffebccc77b08926e7dfe85bd3463e51547976a0",
);
/// A pack, two branches, a merge of them and two notes.
const V080: (&[u8], &[u8], &str) = (
    include_bytes!("data/repository-0.8.0.db"),
    include_bytes!("data/repository-0.8.0.pack"),
    "149366ac25cb4379524f8abaf2a67be0a513abd139cdc8536fdc49f10dcb7c75",
);
struct Home(PathBuf);
impl Drop for Home {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
type Files = BTreeMap<String, Vec<u8>>;
impl Home {
    fn new(test: &str, (db, pack, pin): (&[u8], &[u8], &str)) -> Self {
        let name = format!("knotrail-older-{test}-{}", std::process::id());
        let home = std::env::temp_dir().join(name);
        fs::create_dir(&home).unwrap();
        fs::write(home.join("old"), db).unwrap();
        fs::write(home.join(format!("old.{pin}.pack")), pack).unwrap();
        Self(home)
    }
    fn files(&self) -> Files {
        let all = fs::read_dir(&self.0).unwrap().map(|file| file.unwrap());
        let all = all.filter(|file| file.path().is_file());
        all.map(|file| {
            let name = file.file_name().into_string().unwrap();
            (name, fs::read(file.path()).unwrap())
        })
        .collect()
    }
    fn change(&self, sql: &str) {
        let db = Connection::open(self.0.join("old")).unwrap();
        db.execute_batch(sql).unwrap();
    }
    fn run(&self) -> Output {
        let mut command = Command::new(BIN);
        command.current_dir(&self.0).args(["old", "new"]);
        command.output().unwrap()
    }
    /// Convert, and see that the old files are as they were.
    fn convert(&self) -> Value {
        let old = || {
            let mut files = self.files();
            files.retain(|name, _| !name.starts_with("new"));
            files
        };
        let before = old();
        let out = self.run();
        let said = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "{said}");
        let after = old();
        assert!(after == before);
        serde_json::from_slice(&out.stdout).unwrap()
    }
    /// Refused, and nothing is there that was not before.
    fn refuses(&self, reason: &str) {
        let before = self.files();
        let out = self.run();
        let said = String::from_utf8_lossy(&out.stderr);
        assert!(!out.status.success() && said.contains(reason), "{said}");
        assert!(self.files() == before, "{:?}", self.files().keys());
    }
}
/// Every branch and its commits, all of them audited.
fn heads(file: &Path) -> Vec<(String, String, u64)> {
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
    let db = Connection::open(home.0.join("old")).unwrap();
    let sql = "SELECT branch,lower(hex(tip)) FROM ordered2_head ORDER BY branch";
    let mut rows = db.prepare(sql).unwrap();
    let rows = rows.query_map([], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
    rows.map(|row| row.unwrap()).collect()
}
fn same_heads(home: &Home, commits: &[u64]) {
    let new = heads(&home.0.join("new"));
    let counts: Vec<u64> = new.iter().map(|head| head.2).collect();
    assert_eq!(counts, commits);
    let new: Vec<_> = new.into_iter().map(|(name, tip, _)| (name, tip)).collect();
    assert_eq!(new, old_heads(home));
}

#[test]
fn a_repository_of_v0_4_2_keeps_its_commits() {
    let home = Home::new("042", V042);
    let made = home.convert();
    assert_eq!(made["notes"], 0);
    assert_eq!(made["sessions_left_in_old_file"], json!([]));
    same_heads(&home, &[2, 3]);
}
#[test]
fn a_repository_of_v0_8_0_keeps_commits_branches_and_notes() {
    let home = Home::new("080", V080);
    let made = home.convert();
    let merge = "da88b0b478498f19934c0e176b5779edf32d62e9f90d44485c26f75f98edd256";
    assert_eq!(
        made["branches"][0],
        json!({"branch": "main", "commit": merge, "commits": 4})
    );
    same_heads(&home, &[4, 2]);
    let notes = Repository::look(&home.0.join("new"), |made| made.notes("why"));
    assert_eq!(notes.unwrap(), [&b"a third one"[..], b"another one"]);
    home.refuses("must not exist yet");
}
/// Others may have a session in the same file. It is named and stays there.
#[test]
fn saved_sessions_are_named_and_stay() {
    let home = Home::new("sessions", V080);
    home.change(
        "CREATE TABLE compute_session(name TEXT); INSERT INTO compute_session VALUES('a'),('b');",
    );
    assert_eq!(
        home.convert()["sessions_left_in_old_file"],
        json!(["a", "b"])
    );
    same_heads(&home, &[4, 2]);
}
/// The newest commits can be only in the log.
#[test]
fn what_is_only_in_the_log_is_converted_too() {
    let home = Home::new("log", V080);
    let db = Connection::open(home.0.join("old")).unwrap();
    db.execute_batch(
        "INSERT INTO ordered2_head SELECT 'late',tip FROM ordered2_head WHERE branch='side'",
    )
    .unwrap();
    assert!(home.0.join("old-wal").metadata().unwrap().len() > 0);
    home.convert();
    drop(db);
    same_heads(&home, &[2, 4, 2]);
}
#[test]
fn damage_is_refused_and_leaves_no_repository() {
    for sql in [
        "UPDATE ordered2_segment SET data=zeroblob(length(data))",
        "DELETE FROM ordered2_segment",
        "DELETE FROM ordered2_pack",
        "UPDATE ordered2_head SET tip=zeroblob(32)",
        "UPDATE ordered2_note SET data=x'00'",
    ] {
        let home = Home::new("damage", V080);
        home.change(sql);
        home.refuses("");
    }
    let home = Home::new("gone", V080);
    fs::remove_file(home.0.join(format!("old.{}.pack", V080.2))).unwrap();
    home.refuses("cannot be read");
}
/// Killed again and again a little later. What has the new name is complete, and
/// what else was left is in nobody's way.
#[test]
fn a_stop_leaves_nothing_that_opens_and_is_not_complete() {
    let home = Home::new("killed", V080);
    let mut unfinished = 0;
    for wait in 0..60 {
        let mut command = Command::new(BIN);
        command.current_dir(&home.0).args(["old", "new"]);
        let mut child = command.spawn().unwrap();
        std::thread::sleep(std::time::Duration::from_micros(wait * 500));
        child.kill().unwrap();
        child.wait().unwrap();
        if home.0.join("new").exists() {
            same_heads(&home, &[4, 2]);
            for suffix in ["", "-wal", "-shm", "-journal"] {
                let _ = fs::remove_file(home.0.join(format!("new{suffix}")));
            }
        } else {
            unfinished += 1;
        }
    }
    assert!(unfinished > 0);
    home.convert();
    same_heads(&home, &[4, 2]);
}
