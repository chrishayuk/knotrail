#![cfg(all(feature = "compute", feature = "sqlite"))]
//! What an archive keeps when there is not room for everything.
#[path = "random/congruential_one.rs"]
mod random;
mod saved;

use knotrail::{
    compute::{Archive, Call, Codec, Operations, Session},
    ordered2::{commit, Body, Edit, Graph, Store},
    pin, Pin,
};
use random::Random;
use rusqlite::types::Value;
use saved::*;
use std::sync::Arc;

impl Random {
    fn next(&mut self, below: u64) -> u64 {
        self.draw() % below
    }
}
#[test]
fn a_save_brings_back_what_another_save_dropped() {
    let mut store = Store::new();
    let tip = graph(&mut store);
    let g = Graph::open(&store, tip).unwrap();
    let ours = observed(&g, [1, 2]);

    // Evicted to make room for somebody else.
    let room = 2 * NODES * 8;
    let file = File::new();
    let archive = file.open(room);
    archive.save(NAME, &ours).unwrap();
    archive.save(OTHER, &observed(&g, [7])).unwrap();
    archive.save(NAME, &ours).unwrap();
    assert_eq!(archive.held().unwrap(), room);
    assert_eq!(reruns(&file, &store, &g, room), 0);

    // Dropped because somebody else found it damaged.
    let file = File::new();
    let archive = file.open(ROOMY);
    archive.save(NAME, &ours).unwrap();
    file.run("UPDATE compute_result SET value=zeroblob(8) WHERE sequence=1");
    resume(&archive, &store).settle(&g).unwrap();
    assert_eq!(archive.rejected(), 1);
    archive.save(OTHER, &observed(&g, [7])).unwrap();
    archive.save(NAME, &ours).unwrap();
    assert_eq!(reruns(&file, &store, &g, ROOMY), 0);
}
/// Shows whatever it was told, however long.
struct Texts;
impl Operations for Texts {
    type Value = Vec<u8>;
    type Error = ();
    fn version(&self) -> Pin {
        [2; 32]
    }
    fn run(&self, call: Call<'_, Vec<u8>>) -> Result<Vec<u8>, ()> {
        Ok(call.observed.cloned().unwrap_or_default())
    }
    fn identity(&self, value: &Vec<u8>) -> Pin {
        pin(value)
    }
}
struct Plain;
impl Codec for Plain {
    type Value = Vec<u8>;
    fn version(&self) -> Pin {
        pin(b"the bytes themselves")
    }
    fn encode(&self, value: &Vec<u8>) -> Vec<u8> {
        value.clone()
    }
    fn decode(&self, bytes: &[u8]) -> Option<Vec<u8>> {
        Some(bytes.to_vec())
    }
}
#[test]
fn a_result_is_saved_once_there_is_room_for_it() {
    const ROOM: u64 = 100;
    let mut store = Store::new();
    let node = |id| Edit::PutNode(id, Body::new("Text", 1, &[]).unwrap());
    let prepared = commit(&store, &[], &[node(1), node(2)]).unwrap();
    let tip = prepared.admit(&mut store).unwrap();
    let g = Graph::open(&store, tip).unwrap();
    for shorter in [1, 2] {
        let file = File::new();
        let open = || Arc::new(Archive::open(&file.0.join("archive"), Plain, ROOM).unwrap());
        let archive = open();
        let mut s = Session::new(Texts, &g, LIMITS).unwrap();
        s.observe(&g, [(1, vec![1; 60]), (2, vec![2; 60])]).unwrap();
        archive.save(NAME, &s).unwrap();
        assert_eq!(archive.held().unwrap(), 60);
        s.intervene(&g, 0, shorter, Some(vec![9])).unwrap();
        archive.save(NAME, &s).unwrap();
        let resumed = open().resume(NAME, Texts, &store, LIMITS);
        let mut resumed = resumed.unwrap().unwrap();
        resumed.settle(&g).unwrap();
        assert_eq!(resumed.spent().physical.operations, 0);
    }
}
#[test]
fn what_was_dropped_for_something_large_comes_back_after_it() {
    let mut store = Store::new();
    let node = |id| Edit::PutNode(id, Body::new("Text", 1, &[]).unwrap());
    let prepared = commit(&store, &[], &[node(1), node(2)]).unwrap();
    let tip = prepared.admit(&mut store).unwrap();
    let g = Graph::open(&store, tip).unwrap();
    let file = File::new();
    let open = || Arc::new(Archive::open(&file.0.join("archive"), Plain, 100).unwrap());
    let archive = open();
    let mut s = Session::new(Texts, &g, LIMITS).unwrap();
    s.observe(&g, [(1, vec![1; 40]), (2, vec![2; 40])]).unwrap();
    archive.save(NAME, &s).unwrap();
    s.observe(&g, [(1, vec![3; 60])]).unwrap();
    archive.save(NAME, &s).unwrap();
    assert_eq!(archive.held().unwrap(), 100);
    s.intervene(&g, 1, 1, Some(vec![9])).unwrap();
    archive.save(NAME, &s).unwrap();
    assert_eq!(archive.held().unwrap(), 81);
    let mut resumed = open().resume(NAME, Texts, &store, LIMITS).unwrap().unwrap();
    resumed.settle(&g).unwrap();
    assert_eq!(resumed.spent().physical.operations, 0);
}
/// The file says that a result was used at the end of time.
#[test]
fn a_damaged_order_of_use_starts_anew() {
    let mut store = Store::new();
    let tip = graph(&mut store);
    let g = Graph::open(&store, tip).unwrap();
    let file = File::new();
    file.open(ROOMY).save(NAME, &observed(&g, [1])).unwrap();
    file.run("UPDATE compute_result SET used=9223372036854775807");
    let s = observed(&g, [1, 2]);
    file.open(ROOMY).save(NAME, &s).unwrap();
    assert_eq!(reruns(&file, &store, &g, ROOMY), 0);
}
/// Below, at and beyond what the archive can hold. One more tick costs one
/// tick, however much was saved before.
#[test]
fn a_full_archive_still_writes_only_what_is_new() {
    const TICKS: u64 = 200;
    const RESULT: u64 = 8;
    let mut store = Store::new();
    let tip = graph(&mut store);
    let g = Graph::open(&store, tip).unwrap();
    let all = TICKS * NODES * RESULT;
    for room in [ROOMY, all + 64, all, all - 8, all / 4, NODES * RESULT, 8, 0] {
        let s = observed(&g, (0..TICKS).map(|n| 1000 + n));
        let file = File::new();
        let archive = file.open(room);
        archive.save(NAME, &s).unwrap();
        assert!(archive.written().results * RESULT <= room);
        assert_eq!(archive.held().unwrap(), room.min(all));
        // Another process reads all of it back and says nothing new.
        let limited = Arc::new(file.open_plain(room).with_most_written(400));
        let mut back = resume(&limited, &store);
        back.settle(&g).unwrap();
        limited.save(NAME, &back).unwrap();
        assert_eq!(limited.written().results, 0, "{room}");
        back.change_options(|o| o.evaluation = Default::default());
        for n in 0..3 {
            back.observe(&g, [(1, 5000 + n)]).unwrap();
            limited.save(NAME, &back).unwrap();
            let written = limited.written();
            let new = NODES.min(room / RESULT);
            assert_eq!((written.ticks, written.results), (1, new), "{room}");
        }
        assert_eq!(archive.held().unwrap(), room.min(all + 3 * NODES * RESULT));
    }
}
/// What a correction replaced goes before anything that still holds, and before
/// what others hold.
#[test]
fn superseded_results_go_first() {
    let mut store = Store::new();
    let tip = graph(&mut store);
    let g = Graph::open(&store, tip).unwrap();
    let file = File::new();
    // Three ticks, of which one belongs to somebody else.
    let archive = file.open(3 * NODES * 8);
    let other = observed(&g, [7]);
    archive.save(OTHER, &other).unwrap();
    let mut s = observed(&g, [1, 2]);
    archive.save(NAME, &s).unwrap();
    s.intervene(&g, 1, 1, Some(9)).unwrap();
    archive.save(NAME, &s).unwrap();
    let held: Vec<Value> = file
        .causes()
        .into_iter()
        .map(|row| row[0].clone())
        .collect();
    for cause in live(&other).iter().chain(&live(&s)) {
        assert!(held.contains(cause));
    }
}
/// Two sessions that often have the same causes. What one replaced can still
/// hold in the other, which then has to write it again.
#[test]
fn sessions_that_share_results_get_all_of_theirs_if_they_fit() {
    let mut store = Store::new();
    let tip = graph(&mut store);
    let g = Graph::open(&store, tip).unwrap();
    let (mut full, mut fits) = (0, 0);
    for seed in 0..60 {
        let mut r = Random(seed);
        let room = [64, 96, 128][seed as usize % 3];
        let file = File::new();
        let archive = file.open(room);
        let mut sessions = [NAME, OTHER].map(|name| (name, observed(&g, [1, 2])));
        for _ in 0..40 {
            let (name, s) = &mut sessions[r.next(2) as usize];
            for _ in 0..r.next(3) {
                let (tick, node) = (r.next(s.ticks()), 1 + r.next(NODES));
                let value = [None, Some(1), Some(2)][r.next(3) as usize];
                s.intervene(&g, tick, node, value).unwrap();
            }
            archive.save(name, s).unwrap();
            let mine = live(s);
            let mut all: Vec<_> = sessions.iter().flat_map(|(_, s)| live(s)).collect();
            all.sort_by_key(|cause| format!("{cause:?}"));
            all.dedup();
            if all.len() as u64 * 8 > room {
                full += 1;
                continue;
            }
            fits += 1;
            let held: Vec<Value> = file.causes().into_iter().map(|r| r[0].clone()).collect();
            for cause in &mine {
                assert!(held.contains(cause), "seed {seed}, room {room}");
            }
        }
    }
    assert!(full > 200 && fits > 200, "{full} {fits}");
}
/// Whatever fits is there, and the rest changes how much runs and nothing else.
#[test]
fn an_archive_of_any_size_holds_what_fits() {
    let mut store = Store::new();
    let tip = graph(&mut store);
    let g = Graph::open(&store, tip).unwrap();
    let (mut full, mut fits) = (0, 0);
    for seed in 0..30 {
        let mut r = Random(seed);
        let room = [0, 40, 96, 200, 400, ROOMY][seed as usize % 6];
        let file = File::new();
        let mut archive = file.open(room);
        let mut s = Session::new(Sums, &g, LIMITS).unwrap();
        for _ in 0..40 {
            for _ in 0..r.next(3) {
                let (node, value) = (1 + r.next(NODES), r.next(UNLUCKY + 1));
                let tick = r.next(s.ticks().max(1));
                _ = match r.next(5) {
                    0 if s.ticks() > 0 => s.intervene(&g, tick, node, Some(value)),
                    1 if s.ticks() > 0 => s.intervene(&g, tick, node, None),
                    _ => s.observe(&g, [(node, value)]),
                };
            }
            if r.next(10) == 0 {
                archive.save(NAME, &s).unwrap();
                archive = file.open(room);
                s = resume(&archive, &store);
                s.settle(&g).unwrap();
                s.change_options(|o| o.evaluation = Default::default());
            }
            archive.save(NAME, &s).unwrap();
            let bytes = archive.held().unwrap();
            assert!(bytes <= room);
            let live: std::collections::BTreeSet<_> =
                live(&s).into_iter().map(|c| format!("{c:?}")).collect();
            let held = file.causes().into_iter().map(|row| format!("{:?}", row[0]));
            let missing = live.len() - held.filter(|cause| live.contains(cause)).count();
            match live.len() as u64 * 8 <= room {
                true => {
                    assert_eq!(missing, 0, "seed {seed}, {} live, room {room}", live.len());
                    fits += 1;
                }
                false => {
                    // Nothing else is kept in its place.
                    assert_eq!((live.len() - missing) as u64, room / 8, "seed {seed}");
                    full += 1;
                }
            }
            let mut again = resume(&file.open(room), &store);
            again.settle(&g).unwrap();
            assert_eq!(self::live(&again), self::live(&s));
        }
    }
    assert!(full > 200 && fits > 200, "{full} {fits}");
}
