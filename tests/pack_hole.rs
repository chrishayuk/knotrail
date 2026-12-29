#![cfg(all(feature = "ordered2", feature = "sqlite"))]
//! A commit that is in a pack, and that the damaged directory of the pack does not show.
#[path = "saved/scratch.rs"]
mod scratch;

use knotrail::{ordered2::*, Error, Pin};
use std::{fs, ops::Range};

const HEADER: usize = 32;
const ENTRY: usize = 48;
const LIMIT: usize = 1 << 20;

fn put(id: u64) -> Edit {
    Edit::PutNode(id, Body::new("Op", id, &[]).unwrap())
}
#[derive(Clone, Copy, Debug)]
enum Harm {
    /// One bit of its digest is another one.
    Bit,
    /// The entry of its neighbour lies over its own.
    Neighbour,
}
fn harm(bytes: &mut [u8], objects: usize, pin: &Pin, harm: Harm) {
    let place = |i: usize| -> Range<usize> { HEADER + ENTRY * i..HEADER + ENTRY * (i + 1) };
    let is_it = |i: &usize| bytes[place(*i)].starts_with(pin);
    let at = (0..objects).find(is_it).expect("it is in the pack");
    match harm {
        Harm::Bit => bytes[place(at).start + 3] ^= 0x10,
        Harm::Neighbour => {
            let from = if at + 1 < objects { at + 1 } else { at - 1 };
            bytes.copy_within(place(from), place(at).start);
        }
    }
}
/// Whoever reads the pack for the first time compares its directory before it says that
/// the commit is missing. A store that has read it before still has it.
#[test]
fn a_damaged_directory_of_a_pack_is_not_a_missing_commit() {
    for (victim, kind) in (1..7).flat_map(|v| [(v, Harm::Bit), (v, Harm::Neighbour)]) {
        let dir = scratch::Scratch::new();
        let mut repo = Repository::create(&dir.0.join("graph"), Durability::System).unwrap();
        let (mut mine, mut pins) = (Store::new(), vec![]);
        for id in 1..8 {
            let parents: Vec<Pin> = pins.last().copied().into_iter().collect();
            let next = commit(&mine, &parents, &[put(id)]).unwrap();
            repo.publish("main", &next, &[]).unwrap();
            pins.push(next.admit(&mut mine).unwrap());
        }
        let whole = repo.load(Verify::Now).unwrap();
        let pack = repo.compact(&whole, &[], LIMIT).unwrap();
        let pin = pins[victim];
        let running = repo.load(Verify::OnRead).unwrap();
        assert!(Graph::open(&running, pin).is_ok());

        let mut bytes = fs::read(&pack.path).unwrap();
        harm(&mut bytes, pack.objects as usize, &pin, kind);
        fs::write(&pack.path, &bytes).unwrap();
        let what = format!("{victim}, {kind:?}");

        assert!(Graph::open(&running, pin).is_ok(), "{what}");
        assert!(repo.load(Verify::Now).is_err(), "{what}");
        let on_read = repo.load(Verify::OnRead).unwrap();
        let mapped = repo.load_mapped(fs::read).unwrap();
        for store in [&on_read, &mapped] {
            let opened = Graph::open(store, pin).map(drop);
            assert_eq!(opened, Err(Error::Damaged), "{what}");
        }
        let refused = repo.branch_at("at it", pin, &whole).unwrap_err();
        assert!(
            matches!(refused, Failure::Graph(Error::Damaged)),
            "{what}: {refused:?}"
        );
    }
}
