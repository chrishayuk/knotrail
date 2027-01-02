#![cfg(feature = "dense")]
//! Compact repositories that 0.11.0 wrote: this version opens them, finds the same, and
//! goes on with them.
//!
//! `tests/data/compact-0.11.0` was made by `make.rs.txt` there, an example of the release
//! v0.11.0 (`cargo run --release --features dense --example make -- make DIR`). Then each
//! database had its log folded in with `PRAGMA wal_checkpoint(TRUNCATE)`, and v0.11.0 read
//! the same afterwards. By hand, v0.11.0 and v0.11.1 both refuse what this version writes
//! in them, by name, and leave the files as they are: "it cannot be read without the
//! feature lists, version 1, which this version does not know".
mod stored;

use knotrail::ordered2::*;
use std::{fs, path::Path};
use stored::Scratch;

const DATA: &str = "tests/data/compact-0.11.0";

/// A branch as v0.11.0 saw it: name, tip, occurrences, uses and commits.
type Branch = (&'static str, &'static str, u64, u64, usize);
/// What v0.11.0 said of each repository: its branches, and the indexes it leaves out.
type Said = (&'static str, &'static [Branch], &'static [Derived]);
const SAID: [Said; 2] = [
    (
        "imported",
        &[
            (
                "main",
                "6dfbbc2a955c5c4f0b897f0218695f5d534af005ac70220c62e9d51d9f7b6d60",
                1000,
                3000,
                4,
            ),
            (
                "side",
                "6dfbbc2a955c5c4f0b897f0218695f5d534af005ac70220c62e9d51d9f7b6d60",
                1000,
                3000,
                4,
            ),
        ],
        &[Derived::Incoming, Derived::Owners],
    ),
    (
        "compacted",
        &[(
            "main",
            "5597296b8c17cb186552a83c300c306d6d675b090aa80f0cadd359736721421b",
            1000,
            3000,
            2,
        )],
        &[Derived::Incoming],
    ),
];

fn hex(pin: &[u8; 32]) -> String {
    pin.iter().map(|b| format!("{b:02x}")).collect()
}
fn copied() -> Scratch {
    let scratch = Scratch::new("compact-0-11");
    for entry in fs::read_dir(DATA).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_some_and(|e| e == "txt") {
            continue;
        }
        fs::copy(&path, scratch.0.join(path.file_name().unwrap())).unwrap();
    }
    scratch
}
fn features(file: &Path) -> Vec<String> {
    let db = rusqlite::Connection::open(file).unwrap();
    let mut names = db
        .prepare("SELECT name FROM knotrail_feature ORDER BY name")
        .unwrap();
    let names = names.query_map([], |r| r.get(0)).unwrap();
    names.map(Result::unwrap).collect()
}
#[test]
fn compact_repositories_of_0_11_0_open_and_are_the_same() {
    let scratch = copied();
    for (name, branches, without) in SAID {
        let file = scratch.0.join(format!("{name}.db"));
        let repo = Repository::open(&file, Durability::System).unwrap();
        assert_eq!(repo.without().unwrap(), without, "{name}");
        let store = repo.load(Verify::Now).unwrap();
        let found: Vec<_> = repo.branches().unwrap();
        assert_eq!(found.len(), branches.len(), "{name}");
        for ((branch, tip), (said, pin, nodes, uses, commits)) in found.iter().zip(branches) {
            assert_eq!(
                (branch.as_str(), hex(tip).as_str()),
                (*said, *pin),
                "{name}"
            );
            assert_eq!(
                audit(&store, *tip).unwrap(),
                (*nodes, *uses),
                "{name} {branch}"
            );
            let checked = verify_history(&store, *tip, usize::MAX).unwrap();
            assert_eq!(checked, *commits, "{name} {branch}");
        }
    }
}
#[test]
fn this_version_goes_on_with_them_in_its_own_form() {
    let scratch = copied();
    for (name, branches, _) in SAID {
        let file = scratch.0.join(format!("{name}.db"));
        let mut repo = Repository::open(&file, Durability::System).unwrap();
        let store = repo.load(Verify::OnRead).unwrap();
        let tip = repo.head("main").unwrap().unwrap();
        let body = |id: u64| Body::new("Op", 1, &[("value", Value::Int(-(id as i64)))]).unwrap();
        let edits: Vec<_> = (1..=1000u64)
            .step_by(2)
            .map(|id| Edit::PutNode(id, body(id)))
            .collect();
        let next = commit(&store, &[tip], &edits).unwrap();
        drop(store);
        repo.publish_packed("main", &next, &[]).unwrap();
        let store = repo.load(Verify::Now).unwrap();
        repo.compact_dense(&store, &[], usize::MAX).unwrap();
        drop(store);
        let store = repo.load(Verify::Now).unwrap();
        let tip = repo.head("main").unwrap().unwrap();
        assert_eq!(
            audit(&store, tip).unwrap(),
            (branches[0].2, branches[0].3),
            "{name}"
        );
        let commits = verify_history(&store, tip, usize::MAX).unwrap();
        assert_eq!(commits, branches[0].4 + 1, "{name}");
        drop(store);
        drop(repo);
        let features = features(&file);
        for wanted in ["lists", "places"] {
            assert!(features.iter().any(|f| f == wanted), "{name}: {features:?}");
        }
    }
}
