#![cfg(target_os = "macos")]
//! A disk that becomes full at any moment leaves a complete repository and a
//! success, or an error and no repository.
#[path = "../../tests/stored/disk.rs"]
#[allow(dead_code)]
mod disk;
mod older;
#[path = "../../tests/stored/mod.rs"]
mod stored;

use knotrail_old::{
    journal::Journal,
    snapshot::{encode, Node},
};
use older::*;
use std::fs;
use stored::Scratch;

const REVISIONS: u64 = 3;
const STEP: u64 = 32 << 10;

/// Returns how often it worked and how often it did not.
fn on_a_full_disk(home: &Home, room: std::ops::Range<u64>, commits: &[u64]) -> [u64; 2] {
    let disk = disk::Disk::new();
    let new = disk.path().join("new");
    let mut seen = [0, 0];
    for room in room.step_by(STEP as usize) {
        let filler = disk.fill(room);
        let out = home.run(&["old", new.to_str().unwrap()]);
        let said = String::from_utf8_lossy(&out.stderr);
        assert_eq!(out.status.success(), new.exists(), "{room}: {said}");
        fs::remove_file(filler).unwrap();
        seen[usize::from(!new.exists())] += 1;
        if new.exists() {
            let heads = heads(&new);
            let counts: Vec<_> = heads.iter().map(|head| head.2).collect();
            assert_eq!(counts, commits, "{room}");
        }
        for path in fs::read_dir(disk.path()).unwrap() {
            let path = path.unwrap().path();
            if path.is_file() {
                fs::remove_file(path).unwrap();
            }
        }
    }
    println!("{seen:?}");
    seen
}
#[test]
fn a_repository_on_a_full_disk_is_complete_or_not_there() {
    let home = Home::new("full", V080);
    let seen = on_a_full_disk(&home, 0..20 * STEP, &[4, 2]);
    assert!(!seen.contains(&0), "{seen:?}");
}
#[test]
fn a_journal_on_a_full_disk_is_carried_over_or_not_there() {
    let home = Home::new("full-journal", V080);
    fs::remove_file(home.path("old")).unwrap();
    let mut journal = Journal::open(&home.path("old"), 1 << 20).unwrap();
    let mut root = [0; 32];
    for value in 1..=REVISIONS as i64 {
        let nodes = (1..=1500).map(|id| Node {
            id,
            label: "Op",
            value,
            origin: 1,
        });
        let nodes: Vec<_> = nodes.map(|node| (node, &[][..])).collect();
        root = journal
            .publish(root, &encode(&nodes, root, 1 << 20).unwrap())
            .unwrap();
    }
    drop(journal);
    let seen = on_a_full_disk(&home, 0..28 * STEP, &[REVISIONS]);
    assert!(!seen.contains(&0), "{seen:?}");
}
