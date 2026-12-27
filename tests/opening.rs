#![cfg(all(feature = "compute", feature = "sqlite", unix))]
//! Several that open one new file at once, and names that SQLite reads as URIs.
#[allow(dead_code)]
mod saved;
mod stored;

use knotrail::{compute::Archive, journal::Journal, ordered2::*, snapshot::Error};
use std::{env, fs, io, path::Path, sync::Barrier, thread, time::Duration};
use stored::*;

const LIMIT: usize = 1 << 20;
const ROUNDS: usize = 40;
const AT_ONCE: usize = 8;
const OTHERS: usize = 2000;
/// Each begins a little later, so that one is done while another still looks.
const STEP: Duration = Duration::from_millis(2);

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
/// One that is there with its first pack is not a lost one.
#[test]
fn several_can_create_a_repository_and_publish_packs_at_once() {
    let scratch = Scratch::new("packs-at-once");
    let body = Body::new("Op", 1, &[]).unwrap();
    let first = commit(&Store::new(), &[], &[Edit::PutNode(1, body)]).unwrap();
    // Packs of another repository, so that looking through the directory takes a while.
    for n in 0..OTHERS {
        fs::write(scratch.0.join(format!("other.{n:064x}.pack")), "").unwrap();
    }
    let start = Barrier::new(AT_ONCE);
    for round in 0..ROUNDS {
        let graph = scratch.0.join(format!("graph{round}"));
        thread::scope(|scope| {
            for n in 0..AT_ONCE as u32 {
                let (graph, first, start) = (&graph, &first, &start);
                scope.spawn(move || {
                    start.wait();
                    thread::sleep(STEP * n);
                    let opened = Repository::open_with(graph, Durability::System);
                    let mut repo = opened.unwrap();
                    repo.publish_packed(&format!("branch{n}"), first).unwrap();
                });
            }
        });
    }
}
/// SQLite keeps such a database in memory. Everything written to it was
/// reported as done, and gone when the process ended.
#[test]
fn a_name_that_names_no_file_is_refused() {
    let scratch = Scratch::new("uri");
    let Some(told) = told() else {
        let dir = scratch.0.to_str().unwrap();
        let mut child = again("a_name_that_names_no_file_is_refused", &[dir]);
        assert!(child.status().unwrap().success());
        return;
    };
    env::set_current_dir(&told[0]).unwrap();
    for lost in ["file:graph?mode=memory", ""].map(Path::new) {
        assert!(Repository::open(lost).is_err());
        assert!(Archive::open(lost, saved::Bytes, 0).is_err());
        assert!(Journal::open(lost, LIMIT).is_err());
    }
    assert_eq!(fs::read_dir(".").unwrap().count(), 0);
}
/// Such a name worked before 0.7.8, and named the packs too.
#[test]
fn a_uri_that_names_a_file_still_opens_it() {
    let scratch = Scratch::new("uri-file");
    let Some(told) = told() else {
        let dir = scratch.0.to_str().unwrap();
        let mut child = again("a_uri_that_names_a_file_still_opens_it", &[dir]);
        assert!(child.status().unwrap().success());
        return;
    };
    env::set_current_dir(&told[0]).unwrap();
    let mut store = Store::new();
    let body = Body::new("Op", 1, &[]).unwrap();
    let first = commit(&store, &[], &[Edit::PutNode(1, body)]).unwrap();
    let named = Path::new("file:graph");
    let mut repo = Repository::open(named).unwrap();
    repo.publish_packed("main", &first).unwrap();
    let tip = first.admit(&mut store).unwrap();
    let pack = repo.packs().unwrap().remove(0).path;
    drop(repo);
    for name in [named, Path::new("graph")] {
        let repo = Repository::open(name).unwrap();
        assert_eq!(repo.head("main").unwrap(), Some(tip));
        let store = repo.load(Verify::Now).unwrap();
        assert_eq!(verify_history(&store, tip, LIMIT), Ok::<_, Error>(1));
    }

    let name = pack.file_name().unwrap().to_str().unwrap();
    let old = format!("file:{name}");
    fs::rename(&pack, &old).unwrap();
    let repo = Repository::open(named).unwrap();
    let store = repo.load(Verify::Now).unwrap();
    assert_eq!(verify_history(&store, tip, LIMIT), Ok(1));
    // The name of a backup has to open that backup.
    for name in ["file:copy", ":memory:"] {
        let refused = repo.backup(Path::new(name)).map(drop).unwrap_err();
        assert!(matches!(refused, Failure::Io(e) if e.kind() == io::ErrorKind::InvalidInput));
        assert!(!fs::exists(name).unwrap());
    }
    drop(repo);
    // Without the database, a pack still tells that there was one, whichever of
    // the two names it has.
    fs::remove_file("graph").unwrap();
    for name in [Path::new(&old), &pack] {
        for _ in 0..2 {
            let refused = format!("{:?}", Repository::open(named).map(drop).unwrap_err());
            assert!(refused.contains("the database is lost"), "{refused}");
        }
        if name != pack {
            fs::rename(name, &pack).unwrap();
        }
    }
}
