//! Several chunks of one map and level in one block, and the bytes of each made again.
use super::{
    column::{In, Lookup, Out, Places},
    record::{Parts, Records, MOST},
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

/// First byte of a block.
pub(super) mod form {
    /// Objects as they are.
    pub const PLAIN: u8 = 0;
    pub const CHUNKS: u8 = 1;
    /// Chunks as what differs from others in the same segment, see [`super::later`].
    #[cfg(feature = "dense")]
    pub const LATER: u8 = 2;
}
/// What the chunks of one block can take when they are made again. A record has at most
/// 64 KiB, so no honest block has more.
const LARGEST: usize = (MOST + 1) * (72 << 10);
/// Objects of a block that keeps them as they are.
const PLAIN: usize = 4096;

/// Changes of one block. To read one of them, the others are only passed over.
#[cfg(feature = "dense")]
pub(super) const CHANGES: usize = 64;
/// A chunk as what differs from one that was written before it.
#[cfg(feature = "dense")]
pub(crate) struct Later<'a> {
    /// How many objects before this one its base is.
    pub back: usize,
    /// As [`super::delta`] says.
    pub steps: &'a [u8],
}
/// A block of changes. The tag is that of their map, or 0 if they are of several.
#[cfg(feature = "dense")]
pub(super) fn later(all: &[Later<'_>], tag: u8) -> Vec<u8> {
    let mut out = Out::default();
    out.byte(form::LATER);
    out.byte(tag);
    out.var(all.len() as u64);
    for one in all {
        out.var(one.back as u64);
        out.var(one.steps.len() as u64);
    }
    all.iter().for_each(|one| out.raw(one.steps));
    out.0
}
/// The changes of a block. None if it is of another form.
#[cfg(feature = "dense")]
pub(super) fn read_later(bytes: &[u8]) -> Result<Option<Vec<Later<'_>>>, Error> {
    let mut r = In::new(bytes);
    if r.byte()? != form::LATER {
        return Ok(None);
    }
    r.byte()?;
    let count = r.limited(CHANGES)?;
    let sizes = (0..count).map(|_| Ok((r.limited(u32::MAX as usize)?, r.limited(bytes.len())?)));
    let sizes = sizes.collect::<Result<Vec<_>, Error>>()?;
    let mut all = vec![];
    for (back, len) in sizes {
        let steps = r.raw(len)?;
        all.push(Later { back, steps });
    }
    r.finish()?;
    Ok(Some(all))
}
/// Numbers of the objects in a segment, and back.
pub(super) trait Numbers {
    fn number(&self, id: &Pin) -> Option<usize>;
}
/// The other direction. None if there is no such object.
pub(super) type Named<'n> = &'n dyn Fn(usize) -> Option<Pin>;

/// Which map a chunk belongs to, with its level, if this is a chunk of a graph.
pub(super) fn place(bytes: &[u8]) -> Option<(Map, u8)> {
    let [b'K', b'T', b'R', b'2', b'T', tag, level, 1, ..] = bytes else {
        return None;
    };
    let map = Map::ALL.into_iter().find(|m| m.shape().tag == *tag)?;
    Some((map, *level))
}
pub(super) fn plain(objects: &[&[u8]]) -> Vec<u8> {
    let mut out = Out::default();
    out.byte(form::PLAIN);
    out.var(objects.len() as u64);
    objects.iter().for_each(|o| out.var(o.len() as u64));
    objects.iter().for_each(|o| out.raw(o));
    out.0
}
/// How many entries a chunk of a graph has, if it can be read.
pub(super) fn len(bytes: &[u8], map: Map) -> Option<usize> {
    let chunk = Chunk::open(bytes, map.shape()).ok()?;
    Some(chunk.len)
}
/// The keys of a chunk of level 0 of `N`, and None for anything else or what cannot be read.
#[cfg_attr(not(feature = "dense"), allow(dead_code))]
pub(crate) fn node_keys(bytes: &[u8]) -> Option<Vec<u64>> {
    if place(bytes)? != (Map::Nodes, 0) {
        return None;
    }
    let chunk = Chunk::open(bytes, Map::Nodes.shape()).ok()?;
    (0..chunk.len)
        .map(|i| chunk.key(i).ok().map(|k| k[0]))
        .collect()
}
/// Runs of slots that follow each other in the row of one owner.
fn runs(keys: &[Key]) -> [Vec<u64>; 3] {
    let [mut owners, mut slots, mut lens] = [const { Vec::<u64>::new() }; 3];
    let mut next = None;
    for [owner, slot, _] in keys {
        if next == Some((*owner, *slot)) {
            *lens.last_mut().expect("a run has begun") += 1;
        } else {
            owners.push(*owner);
            slots.push(*slot);
            lens.push(1);
        }
        next = Some((*owner, slot.wrapping_add(1)));
    }
    [owners, slots, lens]
}
/// Write chunks of one map and level, which have at most [`MOST`] entries.
///
/// An error only says that these chunks do not fit this form.
///
/// Their columns can name values of `places`, which has to be ascending, by where they stand
/// in it.
pub(super) fn chunks(
    objects: &[&[u8]],
    (map, level): (Map, u8),
    numbers: &impl Numbers,
    places: Option<&Lookup>,
) -> Result<Vec<u8>, Error> {
    let shape = map.shape();
    let (mut lens, mut keys, mut values) = (vec![], vec![], vec![]);
    for bytes in objects {
        let chunk = Chunk::open(bytes, shape)?;
        lens.push(chunk.len as u64);
        for i in 0..chunk.len {
            keys.push(chunk.key(i)?);
            values.push(chunk.value(i)?);
        }
    }
    if keys.is_empty() || keys.len() > MOST {
        return Err(Error::Limit);
    }
    let mut out = Out(vec![], places);
    out.byte(form::CHUNKS);
    out.byte(shape.tag);
    out.byte(level);
    out.var(objects.len() as u64);
    out.var(objects.iter().map(|o| o.len() as u64).sum());
    out.numbers(&lens, &[]);
    let word = |i: usize| keys.iter().map(|k| k[i]).collect::<Vec<u64>>();
    if level > 0 {
        (0..shape.width).for_each(|i| out.numbers(&word(i), &[]));
        let mut links = vec![];
        for (key, value) in keys.iter().zip(&values) {
            links.push(Link::decode(*key, value)?);
        }
        out.numbers(&links.iter().map(|l| l.count).collect::<Vec<_>>(), &[]);
        // Zero for one in another segment.
        let children: Vec<_> = links.iter().map(|l| numbers.number(&l.pin)).collect();
        let named = children.iter().map(|n| n.map_or(0, |n| n as u64 + 1));
        out.numbers(&named.collect::<Vec<_>>(), &[]);
        for (link, child) in links.iter().zip(children) {
            if child.is_none() {
                out.raw(&link.pin);
            }
        }
        return Ok(out.0);
    }
    match map {
        Map::Nodes | Map::Forward => {
            let is_use = map == Map::Forward;
            if is_use {
                let [owners, slots, lens] = runs(&keys);
                out.var(owners.len() as u64);
                out.numbers(&owners, &[]);
                out.numbers(&slots, &[]);
                out.numbers(&lens, &[]);
            } else {
                out.numbers(&word(0), &[]);
            }
            let parts = keys.iter().zip(&values);
            let parts = parts.map(|(key, value)| Parts::of(key[0], value, is_use));
            super::record::put(&mut out, &parts.collect::<Result<Vec<_>, _>>()?, is_use);
        }
        Map::Reverse => {
            let (targets, owners) = (word(0), word(1));
            out.numbers(&owners, &[]);
            out.numbers(&targets, &[&owners]);
            out.numbers(&word(2), &[&owners, &targets]);
        }
        Map::Edges => {
            let owner = |v: &&[u8]| <[u8; 8]>::try_from(*v).map(u64::from_le_bytes);
            let owners = values.iter().map(owner).collect::<Result<Vec<_>, _>>();
            let owners = owners.map_err(|_| Error::Invalid)?;
            out.numbers(&owners, &[]);
            out.numbers(&word(0), &[&owners]);
        }
    }
    Ok(out.0)
}
/// Make the objects of a block again, which has so many, and give each to `each`, in order.
///
/// **Nothing says yet that they are right.** Whoever gets them compares their digests.
///
/// `places` is the table of places of the pack, if it has one.
pub(super) fn read(
    (bytes, objects): (&[u8], usize),
    named: Named<'_>,
    places: Option<&dyn Places>,
    mut each: impl FnMut(Vec<u8>) -> Result<(), Error>,
) -> Result<(), Error> {
    let mut r = In::placed(bytes, places);
    match r.byte()? {
        form::PLAIN => {
            if r.limited(PLAIN)? != objects {
                return Err(Error::Invalid);
            }
            let sizes: Vec<_> = (0..objects)
                .map(|_| r.limited(bytes.len()))
                .collect::<Result<_, _>>()?;
            let all = sizes.into_iter().map(|size| r.raw(size));
            let all = all.collect::<Result<Vec<_>, _>>()?;
            // Nothing is given before it is known that the block ends there.
            r.finish()?;
            all.into_iter().try_for_each(|bytes| each(bytes.to_vec()))
        }
        form::CHUNKS => read_chunks((r, objects), named, each),
        _ => Err(Error::Unsupported),
    }
}
/// Keys, and what the values are made from.
enum Rest<'a> {
    Links(Vec<u64>, Vec<Pin>),
    Records(Records<'a>),
    Nothing,
    Owners(Vec<u64>),
}
fn read_chunks(
    (mut r, objects): (In<'_>, usize),
    named: Named<'_>,
    mut each: impl FnMut(Vec<u8>) -> Result<(), Error>,
) -> Result<(), Error> {
    let (tag, level) = (r.byte()?, r.byte()?);
    let map = Map::ALL.into_iter().find(|m| m.shape().tag == tag);
    let map = map.ok_or(Error::Invalid)?;
    let (count, room) = (r.limited(MOST)?, r.limited(LARGEST)?);
    if count != objects {
        return Err(Error::Invalid);
    }
    let mut lens = vec![];
    for len in r.numbers(count, &[])? {
        let len = usize::try_from(len).ok().filter(|n| *n <= MAX_ENTRIES);
        lens.push(len.ok_or(Error::Invalid)?);
    }
    let all = lens.iter().try_fold(0usize, |n, len| n.checked_add(*len));
    let all = all
        .filter(|n| (1..=MOST).contains(n))
        .ok_or(Error::Invalid)?;
    let mut keys = vec![Key::default(); all];
    let rest = read_rest(&mut r, (map, level), &mut keys, room, named)?;
    r.finish()?;
    let (mut at, mut value, mut made, mut given) = (0, vec![], 0, 0);
    let mut rest = rest;
    for len in lens {
        let mut entries = Entries::default();
        for key in &keys[at..at + len] {
            value.clear();
            match &mut rest {
                Rest::Links(counts, pins) => {
                    value.extend(pins[at]);
                    value.extend(counts[at].to_le_bytes());
                }
                Rest::Records(records) => records.next(&mut value)?,
                Rest::Owners(owners) => value.extend(owners[at].to_le_bytes()),
                Rest::Nothing => {}
            }
            made += value.len();
            // A name can stand once and be used often, so this can grow out of little.
            if made > room {
                return Err(Error::Invalid);
            }
            entries.push(*key, &value)?;
            at += 1;
        }
        let object = entries.encode(map.shape(), level);
        given += object.len();
        if given > room {
            return Err(Error::Invalid);
        }
        each(object)?;
    }
    Ok(())
}
fn read_rest<'a>(
    r: &mut In<'a>,
    (map, level): (Map, u8),
    keys: &mut [Key],
    room: usize,
    named: Named<'_>,
) -> Result<Rest<'a>, Error> {
    let len = keys.len();
    let set = |keys: &mut [Key], word: usize, column: &[u64]| {
        keys.iter_mut().zip(column).for_each(|(k, v)| k[word] = *v);
    };
    if level > 0 {
        for word in 0..map.shape().width {
            set(keys, word, &r.numbers(len, &[])?);
        }
        let counts = r.numbers(len, &[])?;
        let mut pins = Vec::with_capacity(len);
        for child in r.numbers(len, &[])? {
            pins.push(match child.checked_sub(1) {
                Some(n) => {
                    let n = usize::try_from(n).map_err(|_| Error::Invalid)?;
                    named(n).ok_or(Error::Invalid)?
                }
                None => r.raw(size_of::<Pin>())?.try_into().unwrap_or_default(),
            });
        }
        return Ok(Rest::Links(counts, pins));
    }
    Ok(match map {
        Map::Nodes => {
            let ids = r.numbers(len, &[])?;
            set(keys, 0, &ids);
            Rest::Records(Records::read(r, &ids, false, room)?)
        }
        Map::Forward => {
            let count = r.limited(len)?;
            let owners = r.numbers(count, &[])?;
            let (slots, lens) = (r.numbers(count, &[])?, r.numbers(count, &[])?);
            let mut at = keys.iter_mut();
            for ((owner, slot), len) in owners.iter().zip(slots).zip(lens) {
                for i in 0..len {
                    let slot = slot.wrapping_add(i);
                    *at.next().ok_or(Error::Invalid)? = [*owner, slot, 0];
                }
            }
            if at.next().is_some() {
                return Err(Error::Invalid);
            }
            let owners: Vec<_> = keys.iter().map(|k| k[0]).collect();
            Rest::Records(Records::read(r, &owners, true, room)?)
        }
        Map::Reverse => {
            let owners = r.numbers(len, &[])?;
            let targets = r.numbers(len, &[&owners])?;
            let edges = r.numbers(len, &[&owners, &targets])?;
            set(keys, 0, &targets);
            set(keys, 1, &owners);
            set(keys, 2, &edges);
            Rest::Nothing
        }
        Map::Edges => {
            let owners = r.numbers(len, &[])?;
            set(keys, 0, &r.numbers(len, &[&owners])?);
            Rest::Owners(owners)
        }
    })
}
