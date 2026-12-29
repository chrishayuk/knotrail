#![cfg(all(feature = "compute", feature = "sqlite"))]
//! Files that only v0.9.0 saved. It knows no list of what was in doubt, and nothing is
//! wrong with that: such a file opens for the charge that v0.9.0 has too, unless all of its
//! results are gone.
//!
//! The files were made by this file, which compiles with the released v0.9.0 too:
//! `cargo test --all-features --test held_ticks_old -- --ignored make` there. The file of both
//! versions is made by `make_for_both` here and `go_on_with_both` there.
#[path = "saved/scratch.rs"]
#[allow(dead_code)]
mod scratch;

use knotrail::{compute::*, ordered2::*, pin, Id, Pin};
use scratch::Scratch;
use std::{fs, path::Path, sync::Arc};

const NODES: Id = 3;
const TICKS: u64 = 4;
const ROOMY: u64 = 1 << 20;

/// Adds what it reads to its own number or what was observed.
struct Sums;
impl Operations for Sums {
    type Value = u64;
    type Error = ();
    fn version(&self) -> Pin {
        [1; 32]
    }
    fn identity(&self, value: &u64) -> Pin {
        pin(&value.to_le_bytes())
    }
    fn run(&self, call: Call<'_, u64>) -> Result<u64, ()> {
        let read = call.inputs.iter().filter_map(|input| input.value());
        Ok(read.sum::<u64>() + call.observed.unwrap_or(&call.node.id))
    }
}
struct Plain;
impl Codec for Plain {
    type Value = u64;
    fn version(&self) -> Pin {
        [3; 32]
    }
    fn encode(&self, value: &u64) -> Vec<u8> {
        value.to_le_bytes().to_vec()
    }
    fn decode(&self, bytes: &[u8]) -> Option<u64> {
        Some(u64::from_le_bytes(bytes.try_into().ok()?))
    }
}
/// Which file, and what settling it is charged and restores for nothing: here, and in v0.9.0.
type Paid = (u64, u64);
const FILES: [(&str, Paid, Paid); 4] = [
    // Every result has a row.
    ("whole", (0, 0), (0, 0)),
    // So it was, and then two ticks were corrected and nobody asked.
    ("doubted", (6, 0), (6, 0)),
    // The same, and then another session needed the room.
    ("squeezed", (0, 11), (0, 11)),
    // The same, and then somebody let go of all results. Then v0.9.0 leaves nothing that
    // counts them, as after a loss, so here all of it is charged.
    ("forgotten", (12, 0), (0, 12)),
];
fn path_of(name: &str) -> String {
    format!("tests/data/held-{name}-0.9.0.db")
}
fn options() -> Options {
    Options {
        evaluation: Evaluation::OnDemand,
        ..Options::DEFAULT
    }
}
fn chain() -> Vec<Edit> {
    let body = || Body::new("Sums", 1, &[]).unwrap();
    let mut edits: Vec<_> = (1..=NODES).map(|id| Edit::PutNode(id, body())).collect();
    edits.extend((2..=NODES).map(|id| {
        let read = EdgeDecl {
            id: 100 + id,
            target: id - 1,
            port: 0,
            weight: 1.0,
            body: body(),
        };
        Edit::SetRow(id, vec![read])
    }));
    edits
}
/// The first of two steps, in the version that writes lists: everything is saved, two ticks are
/// corrected, and the list is lost. In `both` somebody lets go of all results before that.
#[test]
#[ignore = "makes a file for the released v0.9.0"]
fn make_for_both() {
    for name in ["both", "taken"] {
        let file = path_of(name);
        let _ = fs::remove_file(&file);
        let mut repo = Repository::create(Path::new(&file), Durability::System).unwrap();
        let first = commit(&Store::new(), &[], &chain()).unwrap();
        repo.publish("base", &first, &[]).unwrap();
        let store = repo.load(Verify::OnRead).unwrap();
        let graph = Graph::open(&store, first.pin()).unwrap();
        let sessions = Arc::new(Sessions::of(&mut repo, Plain, ROOMY).unwrap());
        let mut one = Session::new(Sums, &graph, options()).unwrap();
        for tick in 0..TICKS {
            one.observe(&graph, [(1, 10 * tick)]).unwrap();
        }
        one.settle(&graph).unwrap();
        for tick in 0..2 {
            one.intervene(&graph, tick, 1, Some(7)).unwrap();
        }
        sessions.save(&mut repo, "one", &mut one).unwrap();
        if name == "both" {
            sessions.forget_results(&mut repo).unwrap();
        }
        drop((sessions, repo));
        let db = rusqlite::Connection::open(&file).unwrap();
        db.execute_batch("DELETE FROM knotrail_dropped").unwrap();
        db.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()))
            .unwrap();
    }
}
/// The second step, in the released v0.9.0: it begins to count anew, or another session takes
/// the room.
#[test]
#[ignore = "goes on with that file in the released v0.9.0"]
fn go_on_with_both() {
    for name in ["both", "taken"] {
        let file = path_of(name);
        let mut repo = Repository::open(Path::new(&file), Durability::System).unwrap();
        let store = repo.load(Verify::OnRead).unwrap();
        let sessions = Arc::new(Sessions::of(&mut repo, Plain, ROOMY).unwrap());
        match name {
            "both" => {
                let opened = sessions.open(&repo, "one", Sums, &store, options());
                let mut one = opened.unwrap().unwrap();
                sessions.save(&mut repo, "one", &mut one).unwrap();
            }
            _ => squeeze(&mut repo, &store),
        }
        drop((sessions, repo));
        let db = rusqlite::Connection::open(&file).unwrap();
        db.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()))
            .unwrap();
        drop(db);
        assert_eq!(settled(Path::new(&file)).0, 0, "{name}");
    }
}
/// Another session is saved, and there is too little room for both.
fn squeeze(repo: &mut Repository, store: &Store<'_>) {
    let sessions = Arc::new(Sessions::of(repo, Plain, 900).unwrap());
    let base = repo.head("base").unwrap().unwrap();
    let graph = Graph::open(store, base).unwrap();
    let mut other = Session::new(Sums, &graph, Options::DEFAULT).unwrap();
    for tick in 0..2 {
        other.observe(&graph, [(1, 500 + tick)]).unwrap();
    }
    sessions.save(repo, "other", &mut other).unwrap();
}
#[test]
#[ignore = "makes the files"]
fn make() {
    for (name, _, there) in FILES {
        let file = path_of(name);
        let _ = fs::remove_file(&file);
        let mut repo = Repository::create(Path::new(&file), Durability::System).unwrap();
        let first = commit(&Store::new(), &[], &chain()).unwrap();
        repo.publish("base", &first, &[]).unwrap();
        let store = repo.load(Verify::OnRead).unwrap();
        let graph = Graph::open(&store, first.pin()).unwrap();
        let sessions = Arc::new(Sessions::of(&mut repo, Plain, ROOMY).unwrap());
        let mut one = Session::new(Sums, &graph, options()).unwrap();
        for tick in 0..TICKS {
            one.observe(&graph, [(1, 10 * tick)]).unwrap();
        }
        one.settle(&graph).unwrap();
        sessions.save(&mut repo, "one", &mut one).unwrap();
        if name != "whole" {
            for tick in 0..2 {
                one.intervene(&graph, tick, 1, Some(7)).unwrap();
            }
            sessions.save(&mut repo, "one", &mut one).unwrap();
        }
        match name {
            "forgotten" => sessions.forget_results(&mut repo).unwrap(),
            "squeezed" => squeeze(&mut repo, &store),
            _ => {}
        }
        drop((sessions, repo));
        let db = rusqlite::Connection::open(&file).unwrap();
        db.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()))
            .unwrap();
        assert_eq!(settled(Path::new(&file)), there, "{name}");
    }
}
/// What settling costs, in operations that are charged and in those that are not.
fn settled(file: &Path) -> Paid {
    let scratch = Scratch::new();
    let copy = scratch.0.join("graph");
    fs::copy(file, &copy).unwrap();
    let mut repo = Repository::open(&copy, Durability::System).unwrap();
    let store = repo.load(Verify::OnRead).unwrap();
    let sessions = Arc::new(Sessions::of(&mut repo, Plain, ROOMY).unwrap());
    let opened = sessions.open(&repo, "one", Sums, &store, options());
    let mut one = opened.unwrap().unwrap();
    let graph = Graph::open(&store, one.revision()).unwrap();
    one.settle(&graph).unwrap();
    for tick in 0..TICKS {
        let is_changed = tick < 2 && !file.to_string_lossy().contains("whole");
        let given = if is_changed { 7 } else { 10 * tick };
        assert_eq!(one.value(tick, NODES), Some(&(given + 5)));
    }
    let spent = one.spent();
    (spent.logical.operations, spent.restoring.operations)
}
#[test]
fn a_file_without_a_list_that_is_whole_costs_what_it_did() {
    for (name, here, _) in FILES {
        let paid = settled(Path::new(&path_of(name)));
        assert_eq!(paid, here, "{name}");
    }
}
/// v0.10 wrote to the file, the list was lost, and v0.9.0 counts anew or drops rows without
/// saying that a list is needed. One of the tables of v0.10 is enough to tell that from a file
/// of v0.9.0.
#[test]
fn a_file_of_both_versions_without_a_list_is_paid_for() {
    let lost = [
        "",
        "DROP TABLE knotrail_dropped",
        "DROP TABLE knotrail_doubt",
    ];
    for name in ["both", "taken"] {
        for sql in lost {
            let scratch = Scratch::new();
            let file = scratch.0.join("graph");
            fs::copy(path_of(name), &file).unwrap();
            run(&file, sql);
            let (charged, restored) = settled(&file);
            assert!(charged >= 2 * NODES, "{name}, {sql}: {charged}");
            assert_eq!(restored, 0, "{name}, {sql}");
        }
    }
}
/// A file that only v0.9.0 wrote is believed as long as all rows are there that it counted.
#[test]
fn a_damaged_file_without_a_list_is_paid_for() {
    let scratch = Scratch::new();
    let file = scratch.0.join("squeezed");
    fs::copy(path_of("squeezed"), &file).unwrap();
    run(&file, "DELETE FROM knotrail_placed");
    assert_eq!(settled(&file), (TICKS * NODES, 0));
}
fn run(file: &Path, sql: &str) {
    let db = rusqlite::Connection::open(file).unwrap();
    db.execute_batch(sql).unwrap();
    db.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()))
        .unwrap();
}
/// The same contract as [`Sums`], and it breaks it.
struct Broken;
impl Operations for Broken {
    type Value = u64;
    type Error = ();
    fn version(&self) -> Pin {
        Sums.version()
    }
    fn identity(&self, value: &u64) -> Pin {
        Sums.identity(value)
    }
    fn run(&self, call: Call<'_, u64>) -> Result<u64, ()> {
        Ok(Sums.run(call)? + 1)
    }
}
/// v0.9.0 saved a session with something in doubt. Another one has other results for the same
/// causes, so neither keeps them. That leaves the first gap, and nothing is damaged. The count
/// says by itself that only a list could tell what was in doubt.
#[test]
fn a_result_that_was_contradicted_makes_nothing_free() {
    for sql in ["", "DROP TABLE knotrail_dropped; DROP TABLE knotrail_doubt"] {
        let scratch = Scratch::new();
        let file = scratch.0.join("doubted");
        fs::copy(path_of("doubted"), &file).unwrap();
        let mut repo = Repository::open(&file, Durability::System).unwrap();
        let store = repo.load(Verify::OnRead).unwrap();
        let graph = Graph::open(&store, repo.head("base").unwrap().unwrap()).unwrap();
        let sessions = Arc::new(Sessions::of(&mut repo, Plain, ROOMY).unwrap());
        let mut other = Session::new(Broken, &graph, Options::DEFAULT).unwrap();
        for tick in 0..TICKS {
            other.observe(&graph, [(1, 10 * tick)]).unwrap();
        }
        sessions.save(&mut repo, "other", &mut other).unwrap();
        drop((sessions, repo));
        let gaps = "SELECT count(*) FROM knotrail_derived WHERE session=1 AND gaps<>0";
        let db = rusqlite::Connection::open(&file).unwrap();
        let has_gap: bool = db.query_row(gaps, [], |r| r.get(0)).unwrap();
        assert!(has_gap, "nothing was contradicted");
        drop(db);
        run(&file, sql);
        let (charged, restored) = settled(&file);
        assert!(charged >= 2 * NODES, "{sql}: {charged}");
        assert_eq!(restored, 0, "{sql}");
    }
}
