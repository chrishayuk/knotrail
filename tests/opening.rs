#![cfg(all(feature = "compute", feature = "sqlite", unix))]
//! Several that open one new file at once, and names that SQLite reads as URIs.
#[allow(dead_code)]
mod saved;
mod stored;

use knotrail::{compute::Archive, journal::Journal, ordered2::*, snapshot::Error};
use std::{env, fs, path::Path, thread};
use stored::*;

const LIMIT: usize = 1 << 20;
const ROUNDS: usize = 40;
const AT_ONCE: usize = 8;

#[test]
fn several_can_open_one_new_file_at_once() {
    let scratch = Scratch::new("at-once");
    for round in 0..ROUNDS {
        let names = ["graph", "archive", "journal"];
        let [graph, archive, journal] = names.map(|n| scratch.0.join(format!("{n}{round}")));
        thread::scope(|scope| {
            for _ in 0..AT_ONCE {
                scope.spawn(|| drop(Repository::open_with(&graph, Durability::System).unwrap()));
                scope.spawn(|| drop(Archive::open(&archive, saved::Bytes, 0).unwrap()));
                scope.spawn(|| drop(Journal::open(&journal, LIMIT).unwrap()));
            }
        });
    }
}
/// SQLite keeps such a database in memory. Everything written to it was
/// reported as done, and gone when the process ended.
#[test]
fn a_uri_that_names_no_file_is_refused() {
    let scratch = Scratch::new("uri");
    // Every other test here uses full paths.
    env::set_current_dir(&scratch.0).unwrap();
    let memory = Path::new("file:graph?mode=memory");
    assert!(Repository::open(memory).is_err());
    assert!(Archive::open(memory, saved::Bytes, 0).is_err());
    assert!(Journal::open(memory, LIMIT).is_err());
    assert_eq!(fs::read_dir(".").unwrap().count(), 0);

    // One that names a file worked before, and still does.
    let mut store = Store::new();
    let body = Body::new("Op", 1, &[]).unwrap();
    let first = commit(&store, &[], &[Edit::PutNode(1, body)]).unwrap();
    let named = Path::new("file:graph");
    let mut repo = Repository::open(named).unwrap();
    let pack = repo.publish_packed("main", &first).unwrap();
    let tip = first.admit(&mut store).unwrap();
    drop((repo, pack));
    for name in [named, Path::new("graph")] {
        let repo = Repository::open(name).unwrap();
        assert_eq!(repo.head("main").unwrap(), Some(tip));
        let store = repo.load(Verify::Now).unwrap();
        assert_eq!(verify_history(&store, tip, LIMIT), Ok::<_, Error>(1));
    }
}
