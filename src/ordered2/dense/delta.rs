//! A chunk as what differs from an older chunk of the same map and level.
//!
//! The entries of the new chunk follow in order. Each is an entry of the old one, or has its
//! key and another value, or is written out. What the old one has and nobody takes is passed
//! over. **Nothing here has to be believed:** whoever makes a chunk again compares its digest.
use super::{
    block::{self, Named, Numbers},
    column::{In, Out},
};
use crate::{
    ordered2::{
        schema::Map,
        tree::{
            chunk::{Chunk, Entries, Link, MAX_ENTRIES},
            Key,
        },
    },
    Error, Pin,
};

/// What comes next. A number of these, times [`STEPS`], plus one of the steps.
mod step {
    /// So many entries of the old chunk, as they are.
    pub const TAKE: u64 = 0;
    /// So many entries of the old chunk are not in the new one.
    pub const PASS: u64 = 1;
    /// So many entries with the keys of the next ones in the old chunk. Of each value a
    /// beginning and an end stay.
    pub const CHANGE: u64 = 2;
    /// So many entries that the old chunk does not have.
    pub const ADD: u64 = 3;
    /// As [`CHANGE`], for the names of chunks below: a child and how many more it counts.
    pub const LINK: u64 = 4;
}
const STEPS: u64 = 5;
/// A value of a record has at most 64 KiB, and a chunk so many of them.
const LARGEST: usize = MAX_ENTRIES * (72 << 10);

fn fold(distance: u64) -> u64 {
    (distance << 1) ^ ((distance as i64 >> 63) as u64)
}
fn unfold(folded: u64) -> u64 {
    (folded >> 1) ^ (folded & 1).wrapping_neg()
}
/// How many bytes two values have in common at the beginning, and how many of the rest at
/// the end.
fn common(old: &[u8], new: &[u8]) -> (usize, usize) {
    let same = |(a, b): &(&u8, &u8)| a == b;
    let first = old.iter().zip(new).take_while(same).count();
    let (old, new) = (&old[first..], &new[first..]);
    let last = old.iter().rev().zip(new.iter().rev()).take_while(same);
    (first, last.count())
}
/// Steps of one kind are written together.
#[derive(Default)]
struct Steps {
    out: Out<'static>,
    now: Option<(u64, u64, Out<'static>)>,
}
impl Steps {
    fn add(&mut self, step: u64) -> &mut Out<'static> {
        if self.now.as_ref().is_none_or(|(is, ..)| *is != step) {
            self.end();
        }
        let now = self.now.get_or_insert_with(|| (step, 0, Out::default()));
        now.1 += 1;
        &mut now.2
    }
    fn end(&mut self) {
        if let Some((step, count, what)) = self.now.take() {
            self.out.var(count * STEPS + step);
            self.out.raw(&what.0);
        }
    }
}
/// What makes `new` out of `old`. None if they are no chunks of one map and level.
pub(super) fn between(
    old: &[u8],
    new: &[u8],
    numbers: &(impl Numbers + ?Sized),
) -> Option<Vec<u8>> {
    let (map, level) = block::place(new)?;
    if block::place(old)? != (map, level) {
        return None;
    }
    write(old, new, (map, level), numbers).ok()
}
fn write(
    old: &[u8],
    new: &[u8],
    (map, level): (Map, u8),
    numbers: &(impl Numbers + ?Sized),
) -> Result<Vec<u8>, Error> {
    let shape = map.shape();
    let (old, new) = (Chunk::open(old, shape)?, Chunk::open(new, shape)?);
    let (mut steps, mut at) = (Steps::default(), 0);
    let mut last = Key::default();
    for i in 0..new.len {
        let (key, value) = (new.key(i)?, new.value(i)?);
        while at < old.len && old.key(at)? < key {
            steps.add(step::PASS);
            at += 1;
        }
        if at < old.len && old.key(at)? == key {
            let before = old.value(at)?;
            at += 1;
            if before == value {
                steps.add(step::TAKE);
            } else if level > 0 {
                let (before, link) = (Link::decode(key, before)?, Link::decode(key, value)?);
                let out = steps.add(step::LINK);
                put_child(out, &link.pin, numbers);
                out.var(fold(link.count.wrapping_sub(before.count)));
            } else {
                let (first, end) = common(before, value);
                let out = steps.add(step::CHANGE);
                let middle = &value[first..value.len() - end];
                [first, end, middle.len()]
                    .iter()
                    .for_each(|n| out.var(*n as u64));
                out.raw(middle);
            }
        } else {
            let out = steps.add(step::ADD);
            for word in 0..shape.width {
                out.var(fold(key[word].wrapping_sub(last[word])));
            }
            out.var(value.len() as u64);
            out.raw(value);
        }
        last = key;
    }
    steps.end();
    Ok(steps.out.0)
}
/// The same change with other numbers for the chunks that it names.
pub(super) fn renumber(
    change: &[u8],
    map: Map,
    named: Named<'_>,
    numbers: &(impl Numbers + ?Sized),
) -> Result<Vec<u8>, Error> {
    let (mut r, mut out) = (In::new(change), Out::default());
    while !r.is_empty() {
        let next = r.var()?;
        out.var(next);
        let (count, step) = (next / STEPS, next % STEPS);
        if matches!(step, step::TAKE | step::PASS) {
            continue;
        }
        if count > MAX_ENTRIES as u64 {
            return Err(Error::Invalid);
        }
        for _ in 0..count {
            let vars = match step {
                step::LINK => {
                    let pin = match r.var()?.checked_sub(1) {
                        Some(n) => {
                            let n = usize::try_from(n).map_err(|_| Error::Invalid)?;
                            named(n).ok_or(Error::Invalid)?
                        }
                        None => r.raw(size_of::<Pin>())?.try_into().unwrap_or_default(),
                    };
                    put_child(&mut out, &pin, numbers);
                    out.var(r.var()?);
                    continue;
                }
                step::CHANGE => 2,
                _ => map.shape().width,
            };
            for _ in 0..vars {
                out.var(r.var()?);
            }
            let len = r.limited(change.len())?;
            out.var(len as u64);
            out.raw(r.raw(len)?);
        }
    }
    Ok(out.0)
}
/// The number of a chunk plus one, or 0 and its digest.
fn put_child(out: &mut Out, pin: &Pin, numbers: &(impl Numbers + ?Sized)) {
    let child = numbers.number(pin);
    out.var(child.map_or(0, |n| n as u64 + 1));
    if child.is_none() {
        out.raw(pin);
    }
}
/// Make the new chunk from the old one. Nothing says yet that it is right.
pub(super) fn apply(old: &[u8], change: &[u8], named: Named<'_>) -> Result<Vec<u8>, Error> {
    let (map, level) = block::place(old).ok_or(Error::Invalid)?;
    let shape = map.shape();
    let old = Chunk::open(old, shape)?;
    let (mut r, mut entries, mut at) = (In::new(change), Entries::default(), 0);
    let (mut last, mut value, mut made) = (Key::default(), vec![], 0);
    while !r.is_empty() {
        let next = r.var()?;
        let (count, step) = (next / STEPS, next % STEPS);
        let count = usize::try_from(count)
            .ok()
            .filter(|n| (1..=MAX_ENTRIES).contains(n));
        for _ in 0..count.ok_or(Error::Invalid)? {
            value.clear();
            let mut next = || -> Result<(Key, &[u8]), Error> {
                if at == old.len {
                    return Err(Error::Invalid);
                }
                at += 1;
                Ok((old.key(at - 1)?, old.value(at - 1)?))
            };
            match step {
                step::PASS => {
                    next()?;
                    continue;
                }
                step::TAKE => {
                    let (key, before) = next()?;
                    last = key;
                    value.extend(before);
                }
                step::CHANGE => {
                    let (key, before) = next()?;
                    last = key;
                    let first = r.limited(before.len())?;
                    let end = r.limited(before.len() - first)?;
                    let first = before.get(..first);
                    let end = before.get(before.len() - end..).ok_or(Error::Invalid)?;
                    let len = r.limited(change.len())?;
                    value.extend(first.ok_or(Error::Invalid)?);
                    value.extend(r.raw(len)?);
                    value.extend(end);
                }
                step::LINK => {
                    let (key, before) = next()?;
                    last = key;
                    if level == 0 {
                        return Err(Error::Invalid);
                    }
                    let before = Link::decode(key, before)?;
                    let pin: Pin = match r.var()?.checked_sub(1) {
                        Some(n) => {
                            let n = usize::try_from(n).map_err(|_| Error::Invalid)?;
                            named(n).ok_or(Error::Invalid)?
                        }
                        None => r.raw(size_of::<Pin>())?.try_into().unwrap_or_default(),
                    };
                    let count = before.count.wrapping_add(unfold(r.var()?));
                    value.extend(Link { last, pin, count }.encode());
                }
                _ => {
                    for word in &mut last[..shape.width] {
                        *word = word.wrapping_add(unfold(r.var()?));
                    }
                    let len = r.limited(change.len())?;
                    value.extend(r.raw(len)?);
                }
            }
            made += value.len();
            // An old value can be taken again and again only by a longer change, but it is
            // long itself.
            if made > LARGEST || entries.len() == MAX_ENTRIES {
                return Err(Error::Invalid);
            }
            entries.push(last, &value)?;
        }
    }
    Ok(entries.encode(shape, level))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ordered2::dense::names::Names, pin};
    use std::collections::BTreeMap;

    struct Random(u64);
    impl Random {
        fn below(&mut self, n: u64) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            (self.0.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 11) % n
        }
    }
    type Content = BTreeMap<Key, Vec<u8>>;

    fn key(r: &mut Random, map: Map) -> Key {
        let mut key = Key::default();
        for word in &mut key[..map.shape().width] {
            // Small ones, and some at the very end.
            *word = match r.below(8) {
                0 => u64::MAX - r.below(3),
                _ => r.below(40),
            };
        }
        key
    }
    fn value(r: &mut Random, level: u8, pins: &[Pin]) -> Vec<u8> {
        if level == 0 {
            return (0..r.below(30)).map(|_| r.below(4) as u8).collect();
        }
        let known = pins[r.below(pins.len() as u64) as usize];
        let pin = match r.below(3) {
            0 => pin(&r.below(1 << 40).to_le_bytes()),
            _ => known,
        };
        let last: Key = Key::default();
        let count = r.below(u64::MAX);
        Link { last, pin, count }.encode().to_vec()
    }
    fn chunk(content: &Content, map: Map, level: u8) -> Vec<u8> {
        let mut entries = Entries::default();
        for (key, value) in content {
            entries.push(*key, value).unwrap();
        }
        entries.encode(map.shape(), level)
    }
    /// Any chunk can be made from any other of its map and level, byte for byte. What was
    /// harmed on the way is refused or gives something else, and never ends the process.
    #[test]
    fn a_chunk_is_made_again_from_any_other() {
        let r = &mut Random(11);
        let pins: Vec<Pin> = (0..200u64).map(|n| pin(&n.to_le_bytes())).collect();
        let mut numbers = Names::default();
        assert!(pins.iter().all(|pin| numbers.push(*pin)));
        let named = |n: usize| pins.get(n).copied();
        for round in 0..3_000 {
            let map = Map::ALL[round % Map::ALL.len()];
            let level = r.below(3) as u8;
            let mut content = Content::new();
            for _ in 0..1 + r.below(MAX_ENTRIES as u64 - 20) {
                content.insert(key(r, map), value(r, level, &pins));
            }
            let old = chunk(&content, map, level);
            for _ in 0..r.below(20) {
                match r.below(3) {
                    0 if content.len() > 1 => _ = content.pop_first(),
                    1 => _ = content.insert(key(r, map), value(r, level, &pins)),
                    _ => {
                        let at = r.below(content.len() as u64) as usize;
                        *content.values_mut().nth(at).unwrap() = value(r, level, &pins);
                    }
                }
            }
            let new = chunk(&content, map, level);
            let change = between(&old, &new, &numbers).unwrap();
            assert_eq!(apply(&old, &change, &named).as_ref(), Ok(&new));
            for _ in 0..20 {
                let mut harmed = change.clone();
                match r.below(4) {
                    0 => harmed.truncate(r.below(change.len() as u64) as usize),
                    _ => {
                        let at = r.below(change.len() as u64) as usize;
                        harmed[at] = r.below(256) as u8;
                    }
                }
                _ = apply(&old, &harmed, &named);
                let noise: Vec<u8> = (0..r.below(60)).map(|_| r.below(256) as u8).collect();
                _ = apply(&old, &noise, &named);
            }
        }
    }
    #[test]
    fn chunks_of_different_maps_or_levels_have_no_change_between_them() {
        let content = Content::from([(Key::default(), vec![])]);
        let numbers = Names::default();
        let leaf = chunk(&content, Map::Nodes, 0);
        let other = chunk(&content, Map::Forward, 0);
        assert_eq!(between(&leaf, &other, &numbers), None);
        assert_eq!(between(&leaf, b"no chunk", &numbers), None);
        assert_eq!(between(b"no chunk", &leaf, &numbers), None);
        assert_eq!(apply(b"no chunk", &[], &|_| None), Err(Error::Invalid));
    }
}
