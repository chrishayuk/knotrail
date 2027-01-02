//! Packs and steps that no writer makes, from a review.
use super::*;
use crate::{
    ordered2::{
        schema::Map,
        tree::{chunk::Entries, Key},
        wire::Writer,
    },
    pin, Error, Pin,
};

const ROOM: u64 = 18_948_096;
fn none(_: usize) -> Option<Pin> {
    None
}
struct Unnumbered;
impl block::Numbers for Unnumbered {
    fn number(&self, _: &Pin) -> Option<usize> {
        None
    }
}
fn chunk(map: Map, entries: &[(Key, Vec<u8>)]) -> Vec<u8> {
    let mut all = Entries::default();
    for (key, value) in entries {
        all.push(*key, value).unwrap();
    }
    all.encode(map.shape(), 0)
}
/// A pack of these blocks, with a directory that fits them.
fn forge(blocks: &[(Vec<u8>, Vec<Pin>)]) -> (Vec<u8>, Pin) {
    let (mut out, mut pins, mut places) = (MAGIC.to_vec(), vec![], vec![]);
    for (bytes, ids) in blocks {
        places.push((pins.len() as u64, out.len() as u64));
        out.extend(bytes);
        pins.extend(ids);
    }
    let start = out.len();
    let mut directory = Writer::new();
    pins.iter().for_each(|id: &Pin| directory.raw(id));
    let mut order: Vec<u32> = (0..pins.len() as u32).collect();
    order.sort_by_key(|n| pins[*n as usize]);
    order.iter().for_each(|n| directory.u32(*n));
    for (first, at) in &places {
        directory.u64(*first);
        directory.u64(*at);
    }
    let end = start + directory.len() + FOOT;
    for n in [pins.len(), places.len(), start, end] {
        directory.u64(n as u64);
    }
    directory.raw(MAGIC);
    let directory = directory.finish();
    out.extend(&directory);
    (out, pin(&directory))
}
/// Each group says that one record has millions of a property that is described once.
#[test]
fn more_properties_than_are_described_are_refused() {
    for groups in [1u64, 8, 256] {
        let keys: Vec<u64> = (0..groups).collect();
        let mut out = column::Out::default();
        [1, b'N', 0].into_iter().for_each(|b| out.byte(b));
        out.var(2);
        out.var(ROOM);
        out.numbers(&[groups / 2, groups - groups / 2], &[]);
        out.numbers(&keys, &[]);
        out.var(groups);
        keys.iter().for_each(|n| out.raw(&[1, *n as u8]));
        out.numbers(&keys, &[]);
        for _ in &keys {
            out.numbers(&[1], &[]);
            [1, 0, 4].into_iter().for_each(|n| out.var(n));
            out.numbers(&[ROOM / 4], &[]);
            // Constant columns for which property it is, and for the lengths.
            out.raw(&[0; 6]);
        }
        let read = block::read((&out.0, 2), &none, None, |_| Ok(()));
        assert_eq!(read, Err(Error::Invalid));
    }
}
/// A name stands once, and a million properties use it.
#[test]
fn a_long_name_counts_for_each_property() {
    const MANY: u64 = 1_000_000;
    let mut out = column::Out::default();
    [1, b'N', 0].into_iter().for_each(|b| out.byte(b));
    out.var(1);
    out.var(ROOM);
    out.numbers(&[1], &[]);
    out.numbers(&[1], &[]);
    out.var(1);
    out.byte(255);
    out.raw(&[7; 255]);
    out.numbers(&[0], &[]);
    out.numbers(&[1], &[]);
    out.var(MANY);
    (0..MANY).for_each(|_| out.raw(&[0, 128]));
    (0..MANY).for_each(|_| out.raw(&[0; 3]));
    let read = block::read((&out.0, 1), &none, None, |_| Ok(()));
    assert_eq!(read, Err(Error::Invalid));
}
#[test]
fn a_whole_check_refuses_the_chains_that_a_read_refuses() {
    for len in [8usize, 9, 64] {
        let all = (0..=len as u64).map(|n| {
            let entry = ([1, 0, 0], n.to_le_bytes().to_vec());
            chunk(Map::Nodes, &[entry])
        });
        let all: Vec<_> = all.collect();
        let ids: Vec<Pin> = all.iter().map(|bytes| pin(bytes)).collect();
        let steps = all.windows(2);
        let steps = steps.map(|w| delta::between(&w[0], &w[1], &Unnumbered).unwrap());
        let steps: Vec<_> = steps.collect();
        let later = steps.iter().map(|steps| block::Later { back: 1, steps });
        let later = block::later(&later.collect::<Vec<_>>(), b'N');
        let whole = (block::plain(&[&all[0]]), vec![ids[0]]);
        let (pack, id) = forge(&[whole, (later, ids[1..].to_vec())]);
        let dense = Dense::open(&pack[..], id).unwrap();
        let lost = ids.iter().filter(|id| dense.read(id).is_err()).count();
        assert_eq!(lost, len - 8);
        assert_eq!(dense.verify(2).is_ok(), lost == 0);
        let damaged = dense.damaged().unwrap();
        assert_eq!(
            damaged.iter().map(|(_, ids)| ids.len()).sum::<usize>(),
            lost
        );
    }
}
#[test]
fn a_block_has_to_end_and_to_have_as_many_objects_as_listed() {
    let both = [pin(b"one"), pin(b"two")];
    let good = block::plain(&[b"one", b"two"]);
    let long = [&good[..], b"tail"].concat();
    for (bytes, ids, is_right) in [
        (good.clone(), both.to_vec(), true),
        (long, both.to_vec(), false),
        (good, both[..1].to_vec(), false),
    ] {
        let (pack, id) = forge(&[(bytes, ids)]);
        assert_eq!(
            Dense::open(&pack[..], id).unwrap().verify(1).is_ok(),
            is_right
        );
    }
}
#[test]
fn steps_cannot_double_a_value_or_name_a_child_in_a_leaf() {
    let old = chunk(Map::Nodes, &[([1, 0, 0], vec![3; 40])]);
    let change = |kept: [u64; 2]| {
        let mut out = column::Out::default();
        out.var(5 + 2);
        kept.into_iter().for_each(|n| out.var(n));
        out.var(0);
        delta::apply(&old, &out.0, &none)
    };
    assert_eq!(change([30, 10]).unwrap(), old);
    for kept in [[40, 1], [30, 11], [41, 0]] {
        assert_eq!(change(kept), Err(Error::Invalid));
    }
    let mut out = column::Out::default();
    out.var(5 + 4);
    out.var(0);
    out.raw(&[9; 32]);
    out.var(0);
    assert_eq!(delta::apply(&old, &out.0, &none), Err(Error::Invalid));
}
