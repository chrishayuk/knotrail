#![cfg(feature = "ordered2")]
//! A history carried over from `ordered1` gives every revision back.
use knotrail::{ordered2::*, snapshot::*};
use std::collections::{BTreeMap, BTreeSet};

const ROOM: usize = 1 << 24;
const ROLES: [&str; 2] = ["FEEDS", "USES"];

struct Random(u64);
impl Random {
    fn next(&mut self, n: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % n
    }
}
type Wire = (Id, u32, &'static str, f64, Id);
/// Value and row of every node.
type Plain = BTreeMap<Id, (i64, Vec<Wire>)>;

fn publish(plain: &Plain, parent: Pin) -> Vec<u8> {
    let edge = |(target, port, role, weight, origin): &Wire| Edge {
        target: *target,
        port: *port,
        role,
        weight: *weight,
        origin: *origin,
    };
    let rows: Vec<(_, Vec<_>)> = plain
        .iter()
        .map(|(id, (value, row))| {
            let node = Node {
                id: *id,
                label: "Op",
                value: *value,
                origin: 1 + id % 3,
            };
            (node, row.iter().map(edge).collect())
        })
        .collect();
    let rows: Vec<_> = rows.iter().map(|(node, row)| (*node, &row[..])).collect();
    encode(&rows, parent, ROOM).unwrap()
}
/// One change of a random kind, repeated uses and signed zeros included.
fn change(plain: &mut Plain, r: &mut Random) {
    let ids: Vec<Id> = plain.keys().copied().collect();
    let any = |r: &mut Random| ids[r.next(ids.len() as u64) as usize];
    let id = any(r);
    let to = any(r);
    let role = ROLES[r.next(2) as usize];
    let wire = (
        to,
        r.next(2) as u32,
        role,
        [0.0, -0.0, 0.5][r.next(3) as usize],
        1,
    );
    let row = &mut plain.get_mut(&id).unwrap().1;
    let slot = r.next(row.len() as u64 + 1) as usize;
    match r.next(7) {
        0 => {
            plain.insert(1 + r.next(200), (0, vec![wire]));
        }
        1 if ids.len() > 3 => {
            plain.remove(&id);
            for (_, row) in plain.values_mut() {
                row.retain(|wire| wire.0 != id);
            }
        }
        2 => plain.get_mut(&id).unwrap().0 += 1,
        3 if slot < row.len() => row[slot] = wire,
        4 if slot < row.len() => {
            row.remove(slot);
        }
        5 => row.reverse(),
        _ => row.insert(slot, wire),
    }
}
#[test]
fn every_revision_of_a_random_history_comes_back_byte_for_byte() {
    for seed in 1..=20 {
        let mut r = Random(seed * 0x9e37_79b9);
        let mut plain: Plain = (1..=20).map(|id| (id, (0, vec![]))).collect();
        let mut store = Store::new();
        let mut migration = Migration::new();
        let mut parent = [seed as u8; 32];
        let (mut history, mut owners) = (vec![], BTreeMap::new());
        for _ in 0..40 {
            for _ in 0..r.next(4) {
                change(&mut plain, &mut r);
            }
            let bytes = publish(&plain, parent);
            let source = Snapshot::identify(&bytes, ROOM).unwrap();
            let next = migration.next(&store, source).unwrap();
            // The same revision again does not follow itself.
            assert_eq!(migration.next(&store, source).unwrap_err(), Error::Stale);
            let tip = next.admit(&mut store).unwrap();
            let graph = Graph::open(&store, tip).unwrap();
            for node in graph.nodes().unwrap() {
                for u in graph.row(node.id).unwrap().uses() {
                    assert_eq!(*owners.entry(u.id).or_insert(node.id), node.id);
                }
            }
            let before = std::mem::replace(&mut parent, source.root());
            history.push((tip, before, bytes));
        }
        let tip = history.last().unwrap().0;
        assert_eq!(verify_history(&store, tip, 40), Ok(40));
        for (commit, parent, bytes) in &history {
            let graph = Graph::open(&store, *commit).unwrap();
            assert!(export(&graph, *parent, ROOM).unwrap() == *bytes);
        }
    }
}
#[test]
fn uses_keep_their_ids_where_a_row_shows_that_they_are_the_same() {
    let wire = |to: Id| (to, 0, "FEEDS", 1.0, 1);
    let rows: [(&[Id], &[Id]); 7] = [
        (&[2, 2, 3], &[1, 2, 3]),
        // One in the middle edited in place.
        (&[2, 4, 3], &[1, 2, 3]),
        // Removed. Of two equal uses the first one stays.
        (&[2, 3], &[1, 3]),
        (&[2, 2, 3], &[1, 4, 3]),
        (&[2, 3], &[1, 3]),
        (&[], &[]),
        // An ID that is gone does not come back.
        (&[2, 3], &[5, 6]),
    ];
    let (mut store, mut migration) = (Store::new(), Migration::new());
    let mut parent = Pin::default();
    for (targets, expected) in rows {
        let mut plain: Plain = (1..=4).map(|id| (id, (0, vec![]))).collect();
        plain.get_mut(&1).unwrap().1 = targets.iter().map(|to| wire(*to)).collect();
        let bytes = publish(&plain, parent);
        let source = Snapshot::identify(&bytes, ROOM).unwrap();
        let next = migration.next(&store, source).unwrap();
        let tip = next.admit(&mut store).unwrap();
        let row = Graph::open(&store, tip).unwrap().row(1).unwrap();
        let ids: Vec<_> = row.uses().iter().map(|u| u.id).collect();
        assert_eq!(ids, expected);
        assert_eq!(ids.iter().collect::<BTreeSet<_>>().len(), ids.len());
        parent = source.root();
    }
}
