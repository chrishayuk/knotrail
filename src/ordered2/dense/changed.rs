//! Small segments in which a chunk can be what differs from an older one.
//!
//! | Bytes | Content |
//! |---|---|
//! | 8 | `KTSEG005` |
//! | 4 | Number of objects |
//! | 4 | Length of the segment |
//! | 37 per object | Digest, position of the body (4) and kind (1), by ascending digest. Objects are numbered from 0 in this order |
//! | 32 | Only with [`LISTS_MAGIC`]: the digest of all bodies together |
//! | | The bodies in the same order, without gaps |
//!
//! The pin is the digest of all that comes before the bodies. **What a list of edits rests on is
//! only in its body.** So a segment that has one begins with [`LISTS_MAGIC`], and its pin
//! covers the bodies too. Otherwise two segments with other bodies could have one name. The lower half of a kind is the
//! **depth**: 0 for an object as it is, and otherwise one more than that of its base at the
//! time of writing, at most [`DEEPEST`]. The upper half is then the number of the map, and the
//! body is the first [`NAME`] bytes of the digest of the base, with the steps of [`delta`].
//!
//! **A base lies anywhere in the repository.** It is found by the beginning of its digest. If
//! that leads to another object, the digest of the result says so. A reader refuses a base
//! that is not less deep than what rests on it, so every chain ends.
use super::{
    block::{self, Named, Numbers},
    delta,
};
use crate::{
    ordered2::{
        schema::Map,
        store::ByPin,
        wire::{Reader, PIN},
    },
    Error, Pin,
};
use sha2::{Digest, Sha256};
use std::borrow::Cow;

pub(crate) const MAGIC: &[u8; 8] = b"KTSEG005";
/// Instead of it if there is a list of edits.
pub(crate) const LISTS_MAGIC: &[u8; 8] = b"KTSEG006";
pub(crate) const HEADER: usize = MAGIC.len() + 2 * size_of::<u32>();
pub(crate) const ENTRY: usize = PIN + size_of::<u32>() + 1;
/// How many objects are made, at most, to make one: itself and those below it that are
/// written as changes. The last base is whole.
pub(crate) const DEEPEST: u8 = 8;
/// Bytes of a digest that name a base. To find two objects that agree in them takes about
/// 2^64 digests. Even then the object that is made is refused, since its own digest is whole.
pub(crate) const NAME: usize = 16;
/// A change of more than three quarters saves too little for the reading of a base.
pub(crate) const WORTH: (usize, usize) = (3, 4);
/// At the end of a chain, the first chunk of it is the base of a new one until the change has
/// more than a quarter of the chunk. Each time it is longer, so a whole chunk is less then.
pub(crate) const WORTH_AGAIN: (usize, usize) = (1, 4);
/// A whole chunk of a large commit goes to a dense block, where it takes much less than its
/// length. So a change has to be smaller there.
pub(crate) const WORTH_LARGE: (usize, usize) = (1, 4);
const DEPTH: u8 = 15;
const MAP: u32 = 4;
/// The kind of a list of edits that leaves out what the graph has, see
/// [`list`](super::list). Its body begins with the name of the state of that graph.
pub(crate) const LIST: u8 = 4 << MAP;

pub(crate) type Name = [u8; NAME];
pub(crate) fn name(id: &Pin) -> Name {
    *id.first_chunk().unwrap_or(&[0; NAME])
}
/// The smallest digest with this beginning.
pub(crate) fn least(name: &Name) -> Pin {
    let mut id = [0; PIN];
    id[..NAME].copy_from_slice(name);
    id
}
fn number(map: Map) -> u8 {
    Map::ALL.iter().position(|m| *m == map).unwrap_or(0) as u8
}

/// How a chunk differs from its base. Its links name objects by their number in the segment
/// of the commit that made it.
#[derive(Clone, Debug)]
pub(crate) struct Change {
    pub base: Pin,
    map: Map,
    steps: Vec<u8>,
}
impl Numbers for [Pin] {
    fn number(&self, id: &Pin) -> Option<usize> {
        self.binary_search(id).ok()
    }
}
impl Change {
    /// What makes `new` out of a base, if there is anything.
    pub fn of((base, old): (Pin, &[u8]), new: &[u8], pins: &[Pin]) -> Option<Self> {
        let map = block::place(new)?.0;
        let steps = delta::between(old, new, pins)?;
        Some(Self { base, map, steps })
    }
    /// Whether it has less than this part of the bytes of its chunk.
    pub fn is_below(&self, (part, whole): (usize, usize), chunk: &[u8]) -> bool {
        is_below(NAME + self.steps.len(), (part, whole), chunk)
    }
}
pub(crate) fn is_below(len: usize, (part, whole): (usize, usize), chunk: &[u8]) -> bool {
    len * whole < chunk.len() * part
}
/// The changes that save a good part of their chunks. `bases` has for a new chunk the one
/// that it replaces, and `read` gives the bytes of that.
pub(crate) fn changes<'a>(
    objects: &[(Pin, Vec<u8>)],
    bases: &ByPin<Pin>,
    read: impl Fn(&Pin) -> Option<&'a [u8]>,
) -> ByPin<Change> {
    let mut out = ByPin::default();
    if bases.is_empty() {
        return out;
    }
    let mut pins: Vec<Pin> = objects.iter().map(|(id, _)| *id).collect();
    pins.sort_unstable();
    for (id, body) in objects {
        let base = bases.get(id).and_then(|base| Some((*base, read(base)?)));
        let change = base.and_then(|base| Change::of(base, body, &pins));
        if let Some(change) = change.filter(|change| change.is_below(WORTH, body)) {
            out.insert(*id, change);
        }
    }
    out
}

/// A body before it is written.
pub(crate) enum Body<'a> {
    Whole(Cow<'a, [u8]>),
    /// The change of a commit, and its depth. Its links have the numbers of that segment.
    Change(&'a Change, u8),
    /// Edits without what the graph has.
    List(&'a [u8]),
    /// As it lies in another segment of this kind, with its kind. Its links are right here.
    Moved(u8, Vec<u8>),
}
impl Body<'_> {
    pub fn bytes(&self) -> Vec<u8> {
        self.parts().concat()
    }
    pub fn kind(&self) -> u8 {
        match self {
            Self::Whole(_) => 0,
            Self::Change(change, depth) => depth | (number(change.map) << MAP),
            Self::List(_) => LIST,
            Self::Moved(kind, _) => *kind,
        }
    }
    fn parts(&self) -> [&[u8]; 2] {
        match self {
            Self::Whole(bytes) => [bytes, &[]],
            Self::Change(change, _) => [&change.base[..NAME], &change.steps],
            Self::List(bytes) => [bytes, &[]],
            Self::Moved(_, bytes) => [bytes, &[]],
        }
    }
}
/// Write a segment. Every object is given once.
pub(crate) fn seal(mut objects: Vec<(Pin, Body<'_>)>) -> Result<Vec<u8>, Error> {
    objects.sort_unstable_by_key(|o| o.0);
    let word = |n: usize| u32::try_from(n).map(u32::to_le_bytes);
    let word = |n: usize| word(n).map_err(|_| Error::Limit);
    let len = |body: &Body<'_>| body.parts().iter().map(|part| part.len()).sum::<usize>();
    let has_lists = objects.iter().any(|(_, body)| body.kind() == LIST);
    let start = start(objects.len(), has_lists).ok_or(Error::Limit)?;
    let total = start + objects.iter().map(|(_, body)| len(body)).sum::<usize>();
    let mut out = Vec::with_capacity(total);
    out.extend(if has_lists { LISTS_MAGIC } else { MAGIC });
    out.extend(word(objects.len())?);
    out.extend(word(total)?);
    let mut at = start;
    for (id, body) in &objects {
        out.extend(id);
        out.extend(word(at)?);
        out.push(body.kind());
        at += len(body);
    }
    if has_lists {
        let mut all = Sha256::new();
        for (_, body) in &objects {
            body.parts().iter().for_each(|part| all.update(part));
        }
        out.extend(<Pin>::from(all.finalize()));
    }
    for (_, body) in &objects {
        body.parts().iter().for_each(|part| out.extend(*part));
    }
    Ok(out)
}
/// Where the bodies of so many objects begin.
pub(crate) fn start(objects: usize, has_lists: bool) -> Option<usize> {
    let end = if has_lists { PIN } else { 0 };
    objects.checked_mul(ENTRY)?.checked_add(HEADER + end)
}
/// Whether these first bytes are those of such a segment, and then whether it has lists.
pub(crate) fn form(head: &[u8]) -> Option<bool> {
    match head.first_chunk()? {
        MAGIC => Some(false),
        LISTS_MAGIC => Some(true),
        _ => None,
    }
}
/// Number of objects and the position of the first body, from the first bytes of a segment of
/// this length.
pub(crate) fn measure(head: &[u8], length: usize) -> Result<(usize, usize), Error> {
    let mut r = Reader::new(head);
    r.raw(MAGIC.len())?;
    let has_lists = form(head).ok_or(Error::Unsupported)?;
    let (count, total) = (r.u32()? as usize, r.u32()? as usize);
    let start = start(count, has_lists);
    let start = start.filter(|start| *start <= length);
    (total == length)
        .then_some((count, start.ok_or(Error::Invalid)?))
        .ok_or(Error::Invalid)
}
/// Digest, position and kind of an object, from its entry in a directory.
pub(crate) fn entry(bytes: &[u8]) -> Result<(Pin, usize, u8), Error> {
    let mut r = Reader::new(bytes);
    let (pin, offset) = (r.pin()?, r.u32()? as usize);
    Ok((pin, offset, r.raw(1)?[0]))
}
/// How deep an object of this kind is, or None if there is no such kind.
pub(crate) fn depth(kind: u8) -> Option<u8> {
    let depth = kind & DEPTH;
    ([0, LIST].contains(&kind) || ((1..=DEEPEST).contains(&depth) && map(kind).is_some()))
        .then_some(depth)
}
/// The map of a change.
pub(crate) fn map(kind: u8) -> Option<Map> {
    (kind & DEPTH > 0)
        .then(|| Map::ALL.get(usize::from(kind >> MAP)).copied())
        .flatten()
}
/// The name of its base and the steps, from the body of a change.
pub(crate) fn split(body: &[u8]) -> Result<(&Name, &[u8]), Error> {
    body.split_first_chunk().ok_or(Error::Invalid)
}
/// The object that these steps make of a base. Nothing says yet that it is right.
pub(crate) fn apply(base: &[u8], steps: &[u8], named: Named<'_>) -> Result<Vec<u8>, Error> {
    delta::apply(base, steps, named)
}
impl Change {
    /// As [`apply`], for a change that is not written yet, in a segment of these objects.
    pub fn apply(&self, base: &[u8], pins: &[Pin]) -> Result<Vec<u8>, Error> {
        delta::apply(base, &self.steps, &|n| pins.get(n).copied())
    }
}
/// The body of a change for a segment of these objects. Chunks below are named by their
/// numbers in the segment, so those have to change.
pub(crate) fn moved(
    (kind, body): (u8, &[u8]),
    named: Named<'_>,
    to: &[Pin],
) -> Result<Vec<u8>, Error> {
    let (name, steps) = split(body)?;
    let steps = delta::renumber(steps, map(kind).ok_or(Error::Invalid)?, named, to)?;
    Ok([&name[..], &steps].concat())
}
