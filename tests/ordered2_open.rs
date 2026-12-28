#![cfg(all(feature = "ordered2", feature = "sqlite"))]
//! Opening never creates or changes a file that is not a repository, and
//! creating never touches one that holds something.
use knotrail::ordered2::*;
use rusqlite::Connection;
use std::{
    env, fs, io,
    path::{Path, PathBuf},
    process, thread,
};

const MAIN: &str = "main";
const HOW: Durability = Durability::System;
/// A database of another program, with something in it.
const OTHER: &str = "CREATE TABLE other_program(name TEXT PRIMARY KEY, data BLOB NOT NULL) STRICT;
    INSERT INTO other_program VALUES('first',zeroblob(64));";

struct Scratch(PathBuf);
impl Scratch {
    fn new(name: &str) -> Self {
        let dir = env::temp_dir().join(format!("knotrail-open-{name}-{}", process::id()));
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
fn first() -> Commit {
    let body = Body::new("Step", 1, &[]).unwrap();
    commit(&Store::new(), &[], &[Edit::PutNode(1, body)]).unwrap()
}
fn kind(result: Result<Repository, Failure>) -> Option<io::ErrorKind> {
    match result.err()? {
        Failure::Io(e) => Some(e.kind()),
        other => panic!("{other:?}"),
    }
}
#[test]
fn a_mistyped_path_is_an_error_that_names_it_and_leaves_no_file() {
    let scratch = Scratch::new("missing");
    for path in [scratch.file("grpah"), scratch.file("no/such/directory")] {
        let error = Repository::open(&path, HOW).err().unwrap();
        assert!(
            error.to_string().contains(path.to_str().unwrap()),
            "{error}"
        );
        assert!(!path.exists());
        assert_eq!(
            kind(Repository::open(&path, HOW)),
            Some(io::ErrorKind::NotFound)
        );
    }
}
#[test]
fn other_files_are_refused_and_stay_as_they_were() {
    let scratch = Scratch::new("foreign");
    let other = scratch.file("other");
    Connection::open(&other)
        .unwrap()
        .execute_batch(OTHER)
        .unwrap();
    let text = scratch.file("text");
    fs::write(
        &text,
        "not a database, but longer than its header".repeat(9),
    )
    .unwrap();
    let empty = scratch.file("empty");
    fs::write(&empty, "").unwrap();
    for path in [&other, &text, &empty] {
        let before = fs::read(path).unwrap();
        let refused = Repository::open(path, HOW).err().unwrap();
        match refused {
            Failure::Io(e) => {
                assert_eq!(e.kind(), io::ErrorKind::Unsupported);
                assert!(e.to_string().contains(path.to_str().unwrap()), "{e}");
            }
            Failure::Database(_) => assert_eq!(path, &text),
            other => panic!("{other:?}"),
        }
        assert_eq!(fs::read(path).unwrap(), before);
    }
    for path in [&other, &text] {
        let before = fs::read(path).unwrap();
        assert!(Repository::create(path, HOW).is_err());
        assert_eq!(fs::read(path).unwrap(), before);
    }
    // What an interrupted creation can leave behind.
    Repository::create(&empty, HOW).unwrap();
    Repository::open(&empty, HOW).unwrap();
}
/// Whoever creates it says so, however many try at the same moment.
#[test]
fn many_can_try_to_create_one_repository() {
    let scratch = Scratch::new("many");
    for round in 0..100 {
        let file = scratch.file(&round.to_string());
        let created = thread::scope(|scope| {
            let tries: Vec<_> = (0..8)
                .map(|_| scope.spawn(|| kind(Repository::create(&file, HOW)).is_none()))
                .collect();
            let ends = tries.into_iter().map(|t| t.join().unwrap());
            ends.filter(|is_created| *is_created).count()
        });
        assert_eq!(created, 1, "round {round}");
    }
}
#[test]
fn a_repository_is_created_once_and_its_content_outlives_a_second_try() {
    let scratch = Scratch::new("once");
    let file = scratch.file("graph");
    let create = |_| {
        let file = file.clone();
        thread::spawn(move || kind(Repository::create(&file, HOW)))
    };
    let tries: Vec<_> = (0..8).map(create).collect();
    let ends: Vec<_> = tries.into_iter().map(|t| t.join().unwrap()).collect();
    assert_eq!(ends.iter().filter(|end| end.is_none()).count(), 1);
    let refused = |end: &&Option<io::ErrorKind>| **end == Some(io::ErrorKind::AlreadyExists);
    assert_eq!(ends.iter().filter(refused).count(), 7);

    let tip = Repository::open(&file, HOW)
        .unwrap()
        .publish(MAIN, &first(), &[])
        .unwrap();
    assert!(Repository::create(&file, HOW).is_err());
    let repository = Repository::open(&file, HOW).unwrap();
    assert_eq!(repository.head(MAIN).unwrap(), Some(tip));
}
/// SQLite would read such a name as a URI and make another file, or none.
#[test]
fn a_name_that_looks_like_a_uri_is_a_path() {
    let scratch = Scratch::new("uri");
    // Every other test here uses full paths.
    env::set_current_dir(&scratch.0).unwrap();
    let names = ["copy", "graph"].map(|n| format!("file:{n}?mode=memory"));
    let [copy, graph] = names.each_ref().map(Path::new);
    let repository = Repository::create(graph, HOW).unwrap();
    drop(repository.backup(copy).unwrap());
    drop(repository);
    let there = fs::read_dir(&scratch.0).unwrap();
    let there = there.map(|entry| entry.unwrap().file_name().into_string().unwrap());
    let mut there: Vec<_> = there.collect();
    there.sort();
    assert_eq!(there, names);
    Repository::open(copy, HOW).unwrap();
}
#[test]
fn notes_are_kept_with_a_packed_commit_too() {
    let mut repository = Repository::create(Path::new(":memory:"), HOW).unwrap();
    let note = Note {
        kind: "why".into(),
        data: b"a test".to_vec(),
    };
    let notes = [note];
    repository.publish(MAIN, &first(), &notes).unwrap();
    assert_eq!(repository.notes("why").unwrap(), [b"a test".to_vec()]);

    let scratch = Scratch::new("packed");
    let mut repository = Repository::create(&scratch.file("graph"), HOW).unwrap();
    let tip = repository.publish_packed(MAIN, &first(), &notes).unwrap();
    assert_eq!(repository.notes("why").unwrap(), [b"a test".to_vec()]);
    // A refused publication keeps none.
    let other = Note {
        kind: "why not".into(),
        data: vec![],
    };
    let refused = repository.publish_packed(MAIN, &first(), &[other]);
    assert!(refused.is_err());
    assert!(repository.notes("why not").unwrap().is_empty());
    assert_eq!(repository.head(MAIN).unwrap(), Some(tip));
}
