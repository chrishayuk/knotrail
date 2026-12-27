#![cfg(all(feature = "ordered2", feature = "sqlite"))]
//! Reading a repository leaves no trace, whoever else has it open.
use knotrail::{
    journal::Journal,
    ordered2::{commit, Body, Commit, Durability, Edit, Failure, Note, Repository, Store, Verify},
    Pin,
};
use std::{collections::BTreeMap, env, fs, io, path::PathBuf, process};

const MAIN: &str = "main";
const LIMIT: usize = 1 << 10;

struct Dir(PathBuf);
impl Dir {
    fn new(name: &str) -> Self {
        let dir = env::temp_dir().join(format!("knotrail-read-only-{name}-{}", process::id()));
        fs::create_dir(&dir).unwrap();
        Self(dir)
    }
    fn file(&self) -> PathBuf {
        self.0.join("graph")
    }
    fn content(&self) -> BTreeMap<PathBuf, Vec<u8>> {
        let paths = fs::read_dir(&self.0)
            .unwrap()
            .map(|entry| entry.unwrap().path());
        paths
            .map(|path| (path.clone(), fs::read(path).unwrap()))
            .collect()
    }
}
impl Drop for Dir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
fn add(store: &Store<'_>, parents: &[Pin], id: u64) -> Commit {
    let edit = Edit::PutNode(id, Body::new("Op", id, &[]).unwrap());
    commit(store, parents, &[edit]).unwrap()
}
/// A commit in a pack and one after it, with a note.
fn made(dir: &Dir) -> (Repository, Store<'static>, Pin) {
    let mut repository = Repository::create(&dir.file(), Durability::System).unwrap();
    let mut store = Store::new();
    let first = add(&store, &[], 1);
    repository.publish(MAIN, &first, &[]).unwrap();
    let first = first.admit(&mut store).unwrap();
    repository.compact(&store, LIMIT).unwrap();
    let second = add(&store, &[first], 2);
    let note = Note {
        kind: "why".into(),
        data: vec![1],
    };
    let tip = repository.publish(MAIN, &second, &[note]).unwrap();
    second.admit(&mut store).unwrap();
    (repository, store, tip)
}
/// Read all there is, and be refused whatever would write.
fn use_it(dir: &Dir, store: &Store<'_>, tip: Pin) {
    let index = dir.0.join("graph-shm");
    let content = || {
        let mut content = dir.content();
        // Connections of one process share it, so a writer in this test lets the
        // reader note there what it reads. The tests of the CLI compare it too.
        content.entry(index.clone()).and_modify(Vec::clear);
        content
    };
    let before = content();
    let mut reader = Repository::read_only(&dir.file()).unwrap();
    assert_eq!(reader.branches().unwrap(), [(MAIN.into(), tip)]);
    assert_eq!(reader.notes("why").unwrap(), [[1]]);
    let read = reader.load(Verify::Now).unwrap();
    assert_eq!(knotrail::ordered2::verify_history(&read, tip, LIMIT), Ok(2));
    let next = add(store, &[tip], 3);
    assert!(reader.publish(MAIN, &next, &[]).is_err());
    assert!(reader.publish_packed(MAIN, &next, &[]).is_err());
    assert!(reader.branch("other", MAIN).is_err());
    assert!(reader.branch_at("other", tip, store).is_err());
    let note = Note {
        kind: "why".into(),
        data: vec![2],
    };
    assert!(reader.add_notes(&[note]).is_err());
    assert!(reader.compact(store, LIMIT).is_err());
    assert!(reader.unreferenced().unwrap().is_empty());
    drop(reader);
    assert!(content() == before);
}

#[test]
fn reading_changes_nothing_while_open_after_a_kill_and_when_closed() {
    let dir = Dir::new("states");
    let (repository, store, tip) = made(&dir);
    let wal = dir.0.join("graph-wal");
    assert!(fs::metadata(&wal).unwrap().len() > 0);
    use_it(&dir, &store, tip);
    // The same files without the process that had them open.
    let killed = Dir::new("killed");
    for (path, bytes) in dir.content() {
        fs::write(killed.0.join(path.file_name().unwrap()), bytes).unwrap();
    }
    use_it(&killed, &store, tip);
    drop(repository);
    assert!(!wal.exists());
    use_it(&dir, &store, tip);
    // A copy that can be changed is still made.
    let copy = Dir::new("copy");
    let reader = Repository::read_only(&dir.file()).unwrap();
    let copied = reader.backup(&copy.file()).unwrap();
    assert_eq!(copied.head(MAIN).unwrap(), Some(tip));
}
#[test]
fn nothing_else_is_opened_and_nothing_is_created() {
    let dir = Dir::new("other");
    let missing = Repository::read_only(&dir.file()).err().unwrap();
    assert!(missing.to_string().contains(dir.file().to_str().unwrap()));
    assert!(matches!(missing, Failure::Io(e) if e.kind() == io::ErrorKind::NotFound));
    assert!(Journal::read_only(&dir.file(), LIMIT).is_err());
    assert!(dir.content().is_empty());
    drop(Journal::open(&dir.file(), LIMIT).unwrap());
    let before = dir.content();
    let refused = Repository::read_only(&dir.file()).err().unwrap();
    assert!(matches!(refused, Failure::Io(e) if e.kind() == io::ErrorKind::Unsupported));
    assert!(dir.content() == before);
}
#[test]
fn a_journal_in_a_database_with_a_log_is_read_without_a_trace_too() {
    let dir = Dir::new("journal");
    // A release before 0.8 could turn a journal into such a database.
    drop(Journal::open(&dir.file(), LIMIT).unwrap());
    let database = rusqlite::Connection::open(dir.file()).unwrap();
    database.execute_batch("PRAGMA journal_mode=WAL;").unwrap();
    drop(database);
    let before = dir.content();
    let journal = Journal::read_only(&dir.file(), LIMIT).unwrap();
    assert_eq!(journal.head().unwrap(), Pin::default());
    assert!(dir.content() == before);
    drop(journal);
    assert!(dir.content() == before);
}
