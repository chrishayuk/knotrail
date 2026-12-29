#![cfg(all(feature = "compute", feature = "sqlite"))]
//! Files that only v0.9.0 saved. It knows no list of what was in doubt, and nothing is
//! wrong with that: such a file opens for the charge that v0.9.0 has too, unless all of its
//! results are gone.
//!
//! The files were made by this file, which compiles with the released v0.9.0 too:
//! `cargo test --all-features --test held_ticks_old -- --ignored` there.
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
            "squeezed" => {
                let sessions = Arc::new(Sessions::of(&mut repo, Plain, 900).unwrap());
                let mut other = Session::new(Sums, &graph, Options::DEFAULT).unwrap();
                for tick in 0..2 {
                    other.observe(&graph, [(1, 500 + tick)]).unwrap();
                }
                sessions.save(&mut repo, "other", &mut other).unwrap();
            }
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
