#![cfg(all(feature = "compute", feature = "sqlite", feature = "snapshot"))]
//! Opening an archive or a journal never changes a file that is something else.
use knotrail::{
    compute::{Archive, Codec},
    journal::{self, Journal},
    ordered2::{Durability, Failure, Repository},
    Error,
};
use rusqlite::Connection;
use std::{
    env, fs, io,
    path::{Path, PathBuf},
    process, thread,
};

const ROOM: u64 = 1 << 20;
const LIMIT: usize = 1 << 20;
/// The tables of a file that v0.2.0 to v0.4.1 wrote.
const OLD: &str = "CREATE TABLE compute_session(
      name TEXT PRIMARY KEY,
      digest BLOB NOT NULL CHECK(length(digest)=32),
      evidence BLOB NOT NULL) STRICT;
    CREATE TABLE compute_result(
      sequence INTEGER PRIMARY KEY,
      cause BLOB NOT NULL UNIQUE CHECK(length(cause)=32),
      digest BLOB NOT NULL CHECK(length(digest)=32),
      identity BLOB NOT NULL CHECK(length(identity)=32),
      used INTEGER NOT NULL,
      value BLOB NOT NULL) STRICT;
    INSERT INTO compute_session VALUES('order',zeroblob(32),x'01');";

struct Bytes;
impl Codec for Bytes {
    type Value = Vec<u8>;
    fn version(&self) -> knotrail::Pin {
        knotrail::pin(b"the bytes themselves")
    }
    fn encode(&self, value: &Vec<u8>) -> Vec<u8> {
        value.clone()
    }
    fn decode(&self, bytes: &[u8]) -> Option<Vec<u8>> {
        Some(bytes.to_vec())
    }
}
struct Scratch(PathBuf);
impl Scratch {
    fn new(name: &str) -> Self {
        let dir = env::temp_dir().join(format!("knotrail-archive-{name}-{}", process::id()));
        fs::create_dir(&dir).unwrap();
        Self(dir)
    }
    fn file(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
fn open(file: &Path) -> Result<Archive<Bytes>, Failure> {
    Archive::open(file, Bytes, ROOM)
}
fn refusal(file: &Path) -> String {
    match open(file).err().unwrap() {
        Failure::Io(e) => {
            assert_eq!(e.kind(), io::ErrorKind::Unsupported);
            assert!(e.to_string().contains(file.to_str().unwrap()), "{e}");
            e.to_string()
        }
        other => panic!("{other:?}"),
    }
}
/// Every file beside it too, so that no log is left either.
fn files(dir: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    let paths = fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().path());
    let mut all: Vec<_> = paths.map(|p| (p.clone(), fs::read(p).unwrap())).collect();
    all.sort();
    all
}

#[test]
fn a_file_that_is_no_archive_is_refused_and_stays_as_it_was() {
    let scratch = Scratch::new("foreign");
    let (graph, journal) = (scratch.file("graph"), scratch.file("journal"));
    let (text, old) = (scratch.file("text"), scratch.file("old"));
    drop(Repository::create(&graph, Durability::System).unwrap());
    drop(Journal::open(&journal, LIMIT).unwrap());
    fs::write(
        &text,
        "not a database, but longer than its header".repeat(9),
    )
    .unwrap();
    Connection::open(&old).unwrap().execute_batch(OLD).unwrap();
    let before = files(&scratch.0);
    for file in [&graph, &journal] {
        assert!(refusal(file).contains("not an archive"));
    }
    // It says how to go on.
    assert!(refusal(&old).contains("v0.7.7"));
    assert!(matches!(open(&text), Err(Failure::Database(_))));
    assert!(files(&scratch.0) == before);
}
#[test]
fn a_file_that_is_no_journal_is_refused_and_stays_as_it_was() {
    let scratch = Scratch::new("journal");
    let (graph, archive) = (scratch.file("graph"), scratch.file("archive"));
    drop(Repository::create(&graph, Durability::System).unwrap());
    drop(open(&archive).unwrap());
    let before = files(&scratch.0);
    for file in [&graph, &archive] {
        let refused = Journal::open(file, LIMIT).err().unwrap();
        assert!(matches!(
            refused,
            journal::Failure::Graph(Error::Unsupported)
        ));
    }
    assert!(files(&scratch.0) == before);
}
/// A new or empty file is taken, by everybody who opens it at the same moment.
#[test]
fn many_can_open_one_new_file() {
    let scratch = Scratch::new("many");
    for round in 0..100 {
        let file = scratch.file(&round.to_string());
        if round % 2 == 0 {
            fs::write(&file, "").unwrap();
        }
        thread::scope(|scope| {
            for _ in 0..8 {
                scope.spawn(|| drop(open(&file).unwrap()));
            }
        });
        let journal = scratch.file(&format!("{round}-journal"));
        thread::scope(|scope| {
            for _ in 0..8 {
                scope.spawn(|| drop(Journal::open(&journal, LIMIT).unwrap()));
            }
        });
    }
}
/// SQLite would read such a name as a URI and make another file, or none.
#[test]
fn a_name_that_looks_like_a_uri_is_a_path() {
    let scratch = Scratch::new("uri");
    // Every other test here uses full paths.
    env::set_current_dir(&scratch.0).unwrap();
    let names = ["graph", "copy", "archive", "journal"].map(|n| format!("file:{n}?mode=memory"));
    let [graph, copy, archive, journal] = names.each_ref().map(Path::new);
    let repository = Repository::create(graph, Durability::System).unwrap();
    drop(repository.backup(copy).unwrap());
    drop(repository);
    drop(open(archive).unwrap());
    let head = Journal::open(journal, LIMIT).unwrap().head().unwrap();
    let read = Journal::read_only(journal, LIMIT).unwrap();
    assert_eq!(read.head().unwrap(), head);
    drop(read);
    let there = files(&scratch.0).into_iter();
    let mut there: Vec<_> = there
        .map(|(path, _)| path.file_name().unwrap().to_str().unwrap().to_owned())
        .collect();
    there.sort();
    let mut names = names.to_vec();
    names.sort();
    assert_eq!(there, names);
    Repository::open(copy, Durability::System).unwrap();
}
