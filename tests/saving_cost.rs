#![cfg(all(feature = "compute", feature = "sqlite"))]
//! What a save of one more tick costs behind a log of so many entries, since it looks at
//! all of them. A measurement, so it runs only if asked for:
//!
//! ```sh
//! KNOTRAIL_ENTRIES=1000,10000 KNOTRAIL_BYTES=8,4096 cargo test --release --all-features \
//!     --test saving_cost -- --ignored --nocapture
//! ```
#[path = "saved/scratch.rs"]
mod scratch;

use knotrail::{
    compute::{Call, Codec, Evaluation, Operations, Options, Session, Sessions},
    ordered2::{commit, Body, Durability, Edit, Graph, Repository, Store},
    pin, Pin,
};
use rusqlite::Connection;
use scratch::Scratch;
use std::{env, time::Instant};

const WALK: &str = "SELECT number FROM knotrail_log WHERE session=1 ORDER BY number";

/// Says again what it observed.
struct Echo;
impl Operations for Echo {
    type Value = Vec<u8>;
    type Error = ();
    fn version(&self) -> Pin {
        [1; 32]
    }
    fn run(&self, call: Call<'_, Vec<u8>>) -> Result<Vec<u8>, ()> {
        call.observed.cloned().ok_or(())
    }
    fn identity(&self, value: &Vec<u8>) -> Pin {
        pin(value)
    }
}
struct Plain;
impl Codec for Plain {
    type Value = Vec<u8>;
    fn version(&self) -> Pin {
        pin(b"bytes")
    }
    fn encode(&self, value: &Vec<u8>) -> Vec<u8> {
        value.clone()
    }
    fn decode(&self, bytes: &[u8]) -> Option<Vec<u8>> {
        Some(bytes.to_vec())
    }
}
fn numbers(name: &str, otherwise: &str) -> Vec<u64> {
    let given = env::var(name).unwrap_or(otherwise.into());
    given.split(',').map(|n| n.parse().unwrap()).collect()
}
fn ms(act: impl FnOnce()) -> f64 {
    let begun = Instant::now();
    act();
    begun.elapsed().as_secs_f64() * 1000.0
}
/// The least and the one in the middle.
fn of_many(mut each: Vec<f64>) -> (f64, f64) {
    each.sort_by(f64::total_cmp);
    (each[0], each[each.len() / 2])
}
#[test]
#[ignore = "a measurement, see above"]
fn saving_behind_a_long_log() {
    println!("entries, bytes of a value, bytes of an entry: ms of a save, least and median; ms of the walk alone");
    let entries = numbers("KNOTRAIL_ENTRIES", "1000,10000");
    // Two runs with different numbers of saves show what one costs in instructions.
    let many = numbers("KNOTRAIL_SAVES", "21")[0] as usize;
    for bytes in numbers("KNOTRAIL_BYTES", "8,4096") {
        for entries in entries.iter().copied() {
            let scratch = Scratch::new();
            let file = scratch.0.join("graph");
            let mut repo = Repository::create(&file, Durability::System).unwrap();
            let mut store = Store::new();
            let node = Edit::PutNode(1, Body::new("Echo", 1, &[]).unwrap());
            let made = commit(&store, &[], &[node]).unwrap();
            repo.publish("main", &made, &[]).unwrap();
            let tip = made.admit(&mut store).unwrap();
            let g = Graph::open(&store, tip).unwrap();
            let options = Options {
                evaluation: Evaluation::OnDemand,
                ..Options::DEFAULT
            };
            let sessions = Sessions::of(&mut repo, Plain, 1 << 20).unwrap();
            let mut s = Session::new(Echo, &g, options).unwrap();
            let value = |n: u64| {
                let mut value = vec![7; bytes as usize];
                value[..8].copy_from_slice(&n.to_le_bytes());
                value
            };
            // One entry begins the log.
            for n in 1..entries {
                s.observe(&g, [(1, value(n))]).unwrap();
            }
            sessions.save(&mut repo, "main", &mut s).unwrap();
            let save = |_| {
                s.observe(&g, [(1, value(0))]).unwrap();
                ms(|| sessions.save(&mut repo, "main", &mut s).unwrap())
            };
            let saves = of_many((0..many).map(save).collect());
            let db = Connection::open(&file).unwrap();
            let mut walk = db.prepare(WALK).unwrap();
            let walk = |_| {
                ms(|| {
                    let rows = walk.query_map([], |r| r.get::<_, i64>(0)).unwrap();
                    assert_eq!(rows.map(Result::unwrap).count(), entries as usize + many);
                })
            };
            let walks = of_many((0..21).map(walk).collect());
            let size = "SELECT avg(length(entry)) FROM knotrail_log";
            let size: f64 = db.query_row(size, [], |r| r.get(0)).unwrap();
            println!(
                "{entries}, {bytes}, {size:.0}: {:.2}, {:.2}; {:.2}, {:.2}",
                saves.0, saves.1, walks.0, walks.1
            );
        }
    }
}
