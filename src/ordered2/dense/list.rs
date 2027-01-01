//! The edits of a commit, without the records that its graph has.
//!
//! A commit keeps its edits with every new record in full, and the graph that it makes has
//! nearly all of them too. Here such a record is only said to be the one in the graph.
//! **Nothing here has to be believed:** whoever makes a list again compares its digest.
use super::{
    column::{In, Out},
    map_of,
};
use crate::{
    ordered2::{
        edit::op,
        schema::{node_key, slot_key, Map},
        tree::{chunk::Chunk, Key},
        wire::{Kind, Reader, Writer, WORD},
    },
    Error, Id, Pin,
};
use std::{collections::HashMap, ops::Range};

/// The first steps are the kinds of edits, with their records. These say that the graph has
/// the record.
mod step {
    pub const PUT_NODE: u64 = 6;
    pub const INSERT_EDGE: u64 = 7;
    pub const REPLACE_EDGE: u64 = 8;
    pub const SET_ROW: u64 = 9;
}
const STEPS: u64 = 10;

fn fold(distance: u64) -> u64 {
    (distance << 1) ^ ((distance as i64 >> 63) as u64)
}
fn unfold(folded: u64) -> u64 {
    (folded >> 1) ^ (folded & 1).wrapping_neg()
}
/// Records of the graph that stand together: one occurrence, or uses of one owner.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Wanted {
    is_use: bool,
    id: Id,
    slot: u64,
    len: u64,
    /// Which edit asks.
    edit: usize,
}
impl Wanted {
    fn node(id: Id, edit: usize) -> Self {
        Self {
            is_use: false,
            id,
            slot: 0,
            len: 1,
            edit,
        }
    }
    fn uses(id: Id, slot: u64, len: u64, edit: usize) -> Self {
        Self {
            is_use: true,
            id,
            slot,
            len,
            edit,
        }
    }
    fn key(&self, n: u64) -> Result<Key, Error> {
        let slot = self.slot.checked_add(n).ok_or(Error::Invalid)?;
        let slot = usize::try_from(slot).map_err(|_| Error::Limit)?;
        Ok(match self.is_use {
            true => slot_key(self.id, slot),
            false => node_key(self.id),
        })
    }
    /// Whether this one begins before the other has ended. They are in order.
    fn overlaps(&self, before: &Self) -> bool {
        (self.is_use, self.id) == (before.is_use, before.id)
            && self.slot < before.slot.saturating_add(before.len)
    }
}
/// Where the objects of the graph come from.
pub(crate) trait Fetch<E>: FnMut(&Pin) -> Result<Vec<u8>, E> {}
impl<E, F: FnMut(&Pin) -> Result<Vec<u8>, E>> Fetch<E> for F {}

/// What becomes of the records that were asked for, which come in the order of the graph.
trait Take {
    /// The next record for this edit.
    fn record(&mut self, edit: usize, record: &[u8]);
    /// That was the last one for it.
    fn end(&mut self, edit: usize);
    /// The graph does not have all that this edit asks for.
    fn cancel(&mut self);
}
/// Compares them with those of a list, and keeps none.
struct Same<'a> {
    /// The records of each edit of the list, each behind its length.
    records: Vec<&'a [u8]>,
    /// The edits for which the graph has the same.
    is_same: Vec<bool>,
    /// How many bytes of the present edit were compared.
    at: usize,
    is_other: bool,
}
impl<'a> Same<'a> {
    fn new(records: Vec<&'a [u8]>) -> Self {
        Self {
            is_same: vec![false; records.len()],
            records,
            at: 0,
            is_other: false,
        }
    }
}
impl Take for Same<'_> {
    fn record(&mut self, edit: usize, record: &[u8]) {
        let rest = self.records[edit].get(self.at..).unwrap_or_default();
        let is_same = rest.split_first_chunk().is_some_and(|(len, rest)| {
            *len == (record.len() as u64).to_le_bytes() && rest.starts_with(record)
        });
        self.is_other |= !is_same;
        self.at += WORD + record.len();
    }
    fn end(&mut self, edit: usize) {
        self.is_same[edit] = !self.is_other && self.at == self.records[edit].len();
        self.cancel();
    }
    fn cancel(&mut self) {
        (self.at, self.is_other) = (0, false);
    }
}
/// Keeps them, each behind its length as in a list of edits.
#[derive(Default)]
struct Found {
    bytes: Vec<u8>,
    /// Where those of the present edit begin.
    start: usize,
    /// Edit and place, in ascending order of the edits. Not all are there.
    places: Vec<(usize, Range<usize>)>,
}
impl Found {
    fn of(&self, edit: usize) -> Option<&[u8]> {
        let i = self.places.binary_search_by_key(&edit, |p| p.0).ok()?;
        Some(&self.bytes[self.places[i].1.clone()])
    }
}
impl Take for Found {
    fn record(&mut self, _: usize, record: &[u8]) {
        self.bytes.extend((record.len() as u64).to_le_bytes());
        self.bytes.extend(record);
    }
    fn end(&mut self, edit: usize) {
        self.places.push((edit, self.start..self.bytes.len()));
        self.start = self.bytes.len();
    }
    fn cancel(&mut self) {
        self.bytes.truncate(self.start);
    }
}
/// A walk through one map for what is wanted of it, which is in order.
struct Walk<'w, F, T> {
    fetch: F,
    map: Map,
    wanted: &'w [Wanted],
    /// How many records of the first one are there.
    have: u64,
    take: &'w mut T,
}
impl<F, T: Take> Walk<'_, F, T> {
    fn key(&self) -> Result<Option<Key>, Error> {
        let first = self.wanted.first();
        first.map(|wanted| wanted.key(self.have)).transpose()
    }
    fn next(&mut self) {
        self.wanted = &self.wanted[1..];
        self.have = 0;
    }
    fn down<E: From<Error>>(
        &mut self,
        pin: &Pin,
        expected: Option<(u8, Key)>,
        after: Option<Key>,
    ) -> Result<(), E>
    where
        F: Fetch<E>,
    {
        let bytes = (self.fetch)(pin)?;
        let c = Chunk::open(&bytes, self.map.shape())?;
        if let Some((level, last)) = expected {
            let is_right = c.level == level
                && c.len > 0
                && c.key(c.len - 1)? == last
                && after < Some(c.key(0)?);
            is_right.then_some(()).ok_or(Error::Invalid)?;
        }
        let mut i = 0;
        while let Some(key) = self.key()? {
            // The next one is mostly what comes next.
            if i >= c.len || c.key(i)? != key {
                i = c.lower(&key)?;
            }
            if i >= c.len {
                return Ok(());
            }
            if c.level > 0 {
                let link = c.link(i)?;
                let after = match i.checked_sub(1) {
                    Some(before) => Some(c.key(before)?),
                    None => after,
                };
                self.down(&link.pin, Some((c.level - 1, link.last)), after)?;
                // It had the key or showed that nobody has it.
                let is_further = self.key()?.is_none_or(|now| now > key);
                is_further.then_some(()).ok_or(Error::Invalid)?;
                continue;
            }
            if c.key(i)? != key {
                // The graph has no such record.
                self.take.cancel();
                self.next();
                continue;
            }
            let Wanted { edit, len, .. } = self.wanted[0];
            self.take.record(edit, c.value(i)?);
            self.have += 1;
            i += 1;
            if self.have == len {
                self.take.end(edit);
                self.next();
            }
        }
        Ok(())
    }
}
/// Look for records in order, so that every chunk is read once.
fn find<E: From<Error>>(
    wanted: &[Wanted],
    [nodes, uses]: [Pin; 2],
    mut fetch: impl Fetch<E>,
    take: &mut impl Take,
) -> Result<(), E> {
    let (of_nodes, of_uses) = wanted.split_at(wanted.partition_point(|w| !w.is_use));
    for (map, root, wanted) in [(Map::Nodes, nodes, of_nodes), (Map::Forward, uses, of_uses)] {
        if wanted.is_empty() {
            continue;
        }
        let mut walk = Walk {
            fetch: &mut fetch,
            map,
            wanted,
            have: 0,
            take: &mut *take,
        };
        walk.down(&root, None, None)?;
        // Part of a row can be left over at the end of the map.
        take.cancel();
    }
    Ok(())
}

/// One edit of a list as it is written there.
#[derive(Clone, Copy)]
struct Item<'a> {
    op: u8,
    /// The occurrence, owner or use that it names first.
    id: Id,
    slot: u64,
    /// How many records it has, and their bytes, each behind its length.
    len: u64,
    records: &'a [u8],
}
impl<'a> Item<'a> {
    fn read(r: &mut Reader<'a>) -> Result<Self, Error> {
        let op = r.byte()?;
        let id = if op == op::REPLACE_EDGE { 0 } else { r.u64()? };
        let slot = if op == op::INSERT_EDGE { r.u64()? } else { 0 };
        let len = match op {
            op::PUT_NODE | op::INSERT_EDGE | op::REPLACE_EDGE => 1,
            op::SET_ROW => r.u64()?,
            op::REMOVE_NODE | op::REMOVE_EDGE => 0,
            _ => return Err(Error::Unsupported),
        };
        let before = r.rest();
        for _ in 0..len {
            r.blob()?;
        }
        let records = &before[..before.len() - r.rest().len()];
        Ok(Self {
            op,
            id,
            slot,
            len,
            records,
        })
    }
    /// The identity of the use in the only record.
    fn used(&self) -> Option<Id> {
        let id = self.records.get(WORD..)?.first_chunk()?;
        Some(Id::from_le_bytes(*id))
    }
}
/// The last numbers of both kinds, since the next one is mostly near.
#[derive(Clone, Copy, Default)]
struct Last {
    node: Id,
    edge: Id,
}
impl Last {
    fn of(&mut self, op: u8) -> &mut Id {
        match op {
            op::REMOVE_EDGE => &mut self.edge,
            _ => &mut self.node,
        }
    }
    fn put(&mut self, op: u8, id: Id, out: &mut Out) {
        let last = self.of(op);
        out.var(fold(id.wrapping_sub(*last)));
        *last = id;
    }
    fn get(&mut self, op: u8, from: &mut In<'_>) -> Result<Id, Error> {
        let last = self.of(op);
        *last = last.wrapping_add(unfold(from.var()?));
        Ok(*last)
    }
}
/// Steps of one kind are written together.
#[derive(Default)]
struct Steps {
    out: Out,
    now: Option<(u64, u64, Out)>,
}
impl Steps {
    fn add(&mut self, step: u64) -> &mut Out {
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
/// Owner and slot of a use, by its identity.
pub(crate) type Slots = HashMap<Id, (Id, u64)>;
/// Where each use is that stands in one of these objects.
pub(crate) fn slots<'a>(objects: impl Iterator<Item = &'a [u8]>) -> Result<Slots, Error> {
    let mut out = Slots::new();
    for bytes in objects {
        add_slots(&mut out, bytes)?;
    }
    Ok(out)
}
pub(crate) fn add_slots(out: &mut Slots, bytes: &[u8]) -> Result<(), Error> {
    if map_of(bytes) != Some(Map::Forward) {
        return Ok(());
    }
    let c = Chunk::open(bytes, Map::Forward.shape())?;
    for i in (0..c.len).filter(|_| c.level == 0) {
        let id = c.value(i)?.first_chunk().ok_or(Error::Invalid)?;
        let [owner, slot, _] = c.key(i)?;
        out.insert(Id::from_le_bytes(*id), (owner, slot));
    }
    Ok(())
}
fn begin(list: &[u8]) -> Result<(usize, Reader<'_>), Error> {
    let mut r = Reader::object(list, Kind::Edits)?;
    Ok((r.size()?, r))
}
/// The short form of a list, for a graph with these roots of occurrences and uses. `slots`
/// tells where the graph has a use, as far as that is known.
pub(crate) fn write<E: From<Error>>(
    list: &[u8],
    roots: [Pin; 2],
    slots: &Slots,
    fetch: impl Fetch<E>,
) -> Result<Vec<u8>, E> {
    let (count, all) = begin(list)?;
    let (mut wanted, mut records) = (vec![], vec![]);
    let mut r = all;
    for edit in 0..count {
        let item = Item::read(&mut r)?;
        records.push(item.records);
        let place = || slots.get(&item.used()?).copied();
        wanted.extend(match item.op {
            op::PUT_NODE => Some(Wanted::node(item.id, edit)),
            op::SET_ROW if item.len > 0 => Some(Wanted::uses(item.id, 0, item.len, edit)),
            op::INSERT_EDGE => place()
                .filter(|(owner, _)| *owner == item.id)
                .map(|(owner, slot)| Wanted::uses(owner, slot, 1, edit)),
            op::REPLACE_EDGE => place().map(|(owner, slot)| Wanted::uses(owner, slot, 1, edit)),
            _ => None,
        });
    }
    r.finish()?;
    wanted.sort_unstable();
    // Each record is named once at most, so a reader never makes more than the graph has.
    // Of several edits of one thing the last one is what the graph has.
    wanted.dedup_by(|next, before| {
        let is_same = next.overlaps(before);
        if is_same && next.edit > before.edit {
            *before = *next;
        }
        is_same
    });
    let mut same = Same::new(records);
    find(&wanted, roots, fetch, &mut same)?;
    drop(wanted);
    let (mut steps, mut last, mut r) = (Steps::default(), Last::default(), all);
    for edit in 0..count {
        let item = Item::read(&mut r)?;
        let is_there = same.is_same[edit];
        let place = || item.used().and_then(|id| slots.get(&id)).copied();
        match (item.op, is_there.then(place)) {
            (op::PUT_NODE, Some(_)) => last.put(item.op, item.id, steps.add(step::PUT_NODE)),
            (op::SET_ROW, Some(_)) => {
                let out = steps.add(step::SET_ROW);
                last.put(item.op, item.id, out);
                out.var(item.len);
            }
            (op::INSERT_EDGE, Some(Some((_, slot)))) => {
                let out = steps.add(step::INSERT_EDGE);
                last.put(item.op, item.id, out);
                out.var(item.slot);
                out.var(fold(slot.wrapping_sub(item.slot)));
            }
            (op::REPLACE_EDGE, Some(Some((owner, slot)))) => {
                let out = steps.add(step::REPLACE_EDGE);
                last.put(item.op, owner, out);
                out.var(slot);
            }
            _ => {
                let out = steps.add(item.op.into());
                if item.op != op::REPLACE_EDGE {
                    last.put(item.op, item.id, out);
                }
                if item.op == op::INSERT_EDGE {
                    out.var(item.slot);
                }
                if item.op == op::SET_ROW {
                    out.var(item.len);
                }
                let mut records = Reader::new(item.records);
                while !records.is_empty() {
                    let record = records.blob()?;
                    out.var(record.len() as u64);
                    out.raw(record);
                }
            }
        }
    }
    steps.end();
    let mut out = Out::default();
    out.var(count as u64);
    out.raw(&steps.out.0);
    Ok(out.0)
}
/// One edit of the short form.
struct Short<'a> {
    op: u8,
    id: Id,
    slot: u64,
    len: u64,
    /// What the graph has of it.
    wanted: Option<Wanted>,
    /// Otherwise these records, each behind its length as a var.
    records: &'a [u8],
}
impl Short<'_> {
    /// Whether the records that are written out are these, each behind its length.
    fn has(&self, records: &[u8]) -> Result<bool, Error> {
        let (mut short, mut long) = (In::new(self.records), Reader::new(records));
        while !short.is_empty() && !long.is_empty() {
            let len = short.limited(usize::MAX)?;
            if short.raw(len)? != long.blob()? {
                return Ok(false);
            }
        }
        Ok(short.is_empty() && long.is_empty())
    }
}
/// Goes through the short form.
#[derive(Clone, Copy)]
struct Shorts<'a> {
    from: In<'a>,
    count: u64,
    edit: u64,
    step: u64,
    left: u64,
    last: Last,
}
impl<'a> Shorts<'a> {
    fn new(bytes: &'a [u8]) -> Result<Self, Error> {
        let mut from = In::new(bytes);
        let count = from.var()?;
        Ok(Self {
            from,
            count,
            edit: 0,
            step: 0,
            left: 0,
            last: Last::default(),
        })
    }
    fn next(&mut self) -> Result<Option<Short<'a>>, Error> {
        if self.edit == self.count {
            let is_over = self.left == 0 && self.from.is_empty();
            return is_over.then_some(None).ok_or(Error::Invalid);
        }
        if self.left == 0 {
            let both = self.from.var()?;
            (self.step, self.left) = (both % STEPS, both / STEPS);
            (self.left > 0).then_some(()).ok_or(Error::Invalid)?;
        }
        self.left -= 1;
        let edit = usize::try_from(self.edit).map_err(|_| Error::Limit)?;
        self.edit += 1;
        let op = match self.step {
            step::PUT_NODE => op::PUT_NODE,
            step::INSERT_EDGE => op::INSERT_EDGE,
            step::REPLACE_EDGE => op::REPLACE_EDGE,
            step::SET_ROW => op::SET_ROW,
            step => step as u8,
        };
        let is_named = self.step >= step::PUT_NODE;
        let from = &mut self.from;
        let id = match op == op::REPLACE_EDGE && !is_named {
            true => 0,
            false => self.last.get(op, from)?,
        };
        let slot = if op == op::INSERT_EDGE {
            from.var()?
        } else {
            0
        };
        let len = match op {
            op::SET_ROW => from.var()?,
            op::REMOVE_NODE | op::REMOVE_EDGE => 0,
            _ => 1,
        };
        let wanted = match self.step {
            step::PUT_NODE => Some(Wanted::node(id, edit)),
            step::SET_ROW => Some(Wanted::uses(id, 0, len, edit)),
            step::INSERT_EDGE => {
                let now = slot.wrapping_add(unfold(from.var()?));
                Some(Wanted::uses(id, now, 1, edit))
            }
            step::REPLACE_EDGE => Some(Wanted::uses(id, from.var()?, 1, edit)),
            _ => None,
        };
        let before = *from;
        if !is_named {
            for _ in 0..len {
                let len = from.limited(usize::MAX)?;
                from.raw(len)?;
            }
        }
        Ok(Some(Short {
            op,
            id,
            slot,
            len,
            wanted,
            records: before.until(from),
        }))
    }
}
/// What a short form wants of the graph, in order. Refuses one that names a record twice.
fn wanted_by(mut edits: Shorts<'_>) -> Result<Vec<Wanted>, Error> {
    let mut wanted = vec![];
    while let Some(edit) = edits.next()? {
        wanted.extend(edit.wanted);
    }
    wanted.sort_unstable();
    let is_twice = wanted.windows(2).any(|w| w[1].overlaps(&w[0]));
    (!is_twice && wanted.iter().all(|w| w.len > 0))
        .then_some(wanted)
        .ok_or(Error::Invalid)
}
/// Whether [`make`] gives this list, without a second one in memory.
pub(crate) fn makes<E: From<Error>>(
    short: &[u8],
    roots: [Pin; 2],
    list: &[u8],
    fetch: impl Fetch<E>,
) -> Result<bool, E> {
    let (count, mut r) = begin(list)?;
    let all = Shorts::new(short)?;
    if all.count != count as u64 {
        return Ok(false);
    }
    let (mut edits, mut records) = (all, vec![]);
    while let Some(edit) = edits.next()? {
        let item = Item::read(&mut r)?;
        // A use that is replaced is only named in its record.
        let is_named = item.op == op::REPLACE_EDGE || edit.id == item.id;
        let is_same = (edit.op, edit.slot, edit.len) == (item.op, item.slot, item.len) && is_named;
        if !is_same || (edit.wanted.is_none() && !edit.has(item.records)?) {
            return Ok(false);
        }
        records.push(item.records);
    }
    r.finish()?;
    let wanted = wanted_by(all)?;
    let mut same = Same::new(records);
    find(&wanted, roots, fetch, &mut same)?;
    Ok(wanted.iter().all(|wanted| same.is_same[wanted.edit]))
}
/// Make a list again. Nothing says yet that it is right.
pub(crate) fn make<E: From<Error>>(
    short: &[u8],
    roots: [Pin; 2],
    fetch: impl Fetch<E>,
) -> Result<Vec<u8>, E> {
    let all = Shorts::new(short)?;
    let wanted = wanted_by(all)?;
    let asked = wanted.len();
    let mut found = Found::default();
    find(&wanted, roots, fetch, &mut found)?;
    drop(wanted);
    if found.places.len() != asked {
        return Err(Error::Invalid.into());
    }
    found.places.sort_unstable_by_key(|place| place.0);
    let mut out = Writer::object(Kind::Edits);
    out.u64(all.count);
    let mut edits = all;
    while let Some(edit) = edits.next()? {
        out.byte(edit.op);
        if edit.op != op::REPLACE_EDGE {
            out.u64(edit.id);
        }
        match edit.op {
            op::INSERT_EDGE => out.u64(edit.slot),
            op::SET_ROW => out.u64(edit.len),
            _ => {}
        }
        match edit.wanted {
            Some(wanted) => out.raw(found.of(wanted.edit).ok_or(Error::Invalid)?),
            None => {
                let mut records = In::new(edit.records);
                while !records.is_empty() {
                    let len = records.limited(usize::MAX)?;
                    out.blob(records.raw(len)?);
                }
            }
        }
    }
    Ok(out.finish())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ordered2::{
        commit, edit, header::Header, schema::Roots, store::Objects, Body, EdgeDecl, Edit, Store,
        Value,
    };

    fn body(n: u64) -> Body {
        Body::new("Op", 1, &[("n", Value::Uint(n))]).unwrap()
    }
    fn edge(id: Id, target: Id) -> EdgeDecl {
        EdgeDecl {
            id,
            target,
            port: 0,
            weight: 1.0,
            body: body(id),
        }
    }
    /// A store with the graph that some edits make, its roots and its list of edits.
    struct Made {
        store: Store<'static>,
        roots: [Pin; 2],
        list: Vec<u8>,
        slots: Slots,
    }
    impl Made {
        fn of(edits: &[Edit]) -> Self {
            Self::if_it_fits(edits).unwrap()
        }
        fn if_it_fits(edits: &[Edit]) -> Option<Self> {
            let mut store = Store::new();
            let first: Vec<_> = (1..=900)
                .map(|id| Edit::PutNode(id, body(id)))
                .chain((1..=300).map(|id| {
                    let uses = (0..3).map(|n| edge(id * 10 + n, id + 300 * n));
                    Edit::SetRow(id, uses.collect())
                }))
                .collect();
            let first = commit(&store, &[], &first).unwrap();
            let first = first.admit(&mut store).unwrap();
            let next = commit(&store, &[first], edits).ok()?;
            let bodies: Vec<_> = next.segment().objects().unwrap().collect();
            let slots = slots(bodies.iter().map(|o| o.1)).unwrap();
            let tip = next.admit(&mut store).unwrap();
            let header = Header::load(&store, &tip).unwrap();
            let roots = Roots::load(&store, &header.state).unwrap();
            let list = store.get(&header.changes).unwrap().to_vec();
            assert_eq!(edit::decode(&list).unwrap(), edits);
            Some(Self {
                roots: [roots[Map::Nodes], roots[Map::Forward]],
                store,
                list,
                slots,
            })
        }
        fn fetch(&self) -> impl Fetch<Error> + '_ {
            |id: &Pin| Ok(self.store.get(id)?.to_vec())
        }
        fn short(&self) -> Vec<u8> {
            write(&self.list, self.roots, &self.slots, self.fetch()).unwrap()
        }
        /// Whoever only compares says the same of every short form.
        fn make(&self, short: &[u8]) -> Result<Vec<u8>, Error> {
            let list = make(short, self.roots, self.fetch());
            let is_this = makes(short, self.roots, &self.list, self.fetch());
            assert_eq!(is_this == Ok(true), list.as_ref() == Ok(&self.list));
            list
        }
    }
    fn every_kind() -> Vec<Edit> {
        let put = |id, n| Edit::PutNode(id, body(n));
        vec![
            put(7, 70),
            // The second one is what the graph has.
            put(8, 80),
            put(8, 81),
            // As it was before.
            put(9, 9),
            Edit::SetRow(5, vec![]),
            Edit::SetRow(900, vec![]),
            Edit::SetRow(11, vec![edge(5_000, 1), edge(5_001, 2)]),
            // The first use moves on, so its slot is another one at the end.
            Edit::InsertEdge(12, 0, edge(5_002, 3)),
            Edit::InsertEdge(12, 0, edge(5_003, 4)),
            // Replaced and removed again by later ones.
            Edit::InsertEdge(13, 1, edge(5_004, 5)),
            Edit::ReplaceEdge(edge(5_004, 6)),
            Edit::InsertEdge(14, 3, edge(5_005, 5)),
            Edit::RemoveEdge(5_005),
            Edit::ReplaceEdge(edge(200, 8)),
            Edit::RemoveEdge(210),
            Edit::SetRow(30, vec![edge(5_006, 1)]),
            Edit::SetRow(30, vec![edge(5_007, 1), edge(5_008, 1)]),
            put(2_000, 1),
            Edit::RemoveNode(2_000),
            put(u64::MAX, 3),
        ]
    }
    #[test]
    fn every_kind_of_edit_comes_back() {
        let edits = every_kind();
        let made = Made::of(&edits);
        let short = made.short();
        assert!(short.len() * 2 < made.list.len(), "{}", short.len());
        // Of two edits of one occurrence only the first is written out.
        let twice = [8, 9].map(|n| Edit::PutNode(8, body(n)));
        let (once, twice) = (Made::of(&twice[1..]), Made::of(&twice));
        assert!(twice.short().len() < once.short().len() + once.list.len());
        assert_eq!(made.make(&short).as_deref(), Ok(&made.list[..]));
        // Each alone too, where it can stand alone.
        for edit in &edits {
            let store = std::panic::catch_unwind(|| Made::of(std::slice::from_ref(edit)));
            if let Ok(made) = store {
                assert_eq!(made.make(&made.short()).as_deref(), Ok(&made.list[..]));
            }
        }
        // Nobody knows where uses are: they are written out.
        let unknown = Slots::new();
        let long = write(&made.list, made.roots, &unknown, made.fetch()).unwrap();
        assert!(long.len() > short.len());
        assert_eq!(made.make(&long).as_deref(), Ok(&made.list[..]));
    }
    /// Many edits of the same few things, and then the short form with something wrong.
    #[test]
    fn random_lists_come_back() {
        const ROUNDS: u64 = 300;
        let mut random = 77_u64;
        let mut below = |n: u64| {
            random ^= random << 13;
            random ^= random >> 7;
            random ^= random << 17;
            (random.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 11) % n
        };
        let mut lists = 0;
        for round in 0..ROUNDS {
            let mut fresh = 10_000 + round * 100;
            let mut edits = vec![];
            for _ in 0..1 + below(12) {
                let owner = 20 + below(4);
                let used = [owner * 10 + below(3), fresh][below(2) as usize];
                fresh += 1;
                edits.push(match below(7) {
                    0 | 1 => Edit::PutNode([owner, 901][below(2) as usize], body(below(3))),
                    2 => Edit::RemoveNode(901),
                    3 => Edit::InsertEdge(owner, below(4) as usize, edge(fresh, 1 + below(2))),
                    4 => Edit::ReplaceEdge(edge(used, 1 + below(3))),
                    5 => Edit::RemoveEdge(used),
                    _ => {
                        let uses = (0..below(4)).map(|n| edge(fresh + 50 + n, 1 + below(2)));
                        Edit::SetRow(owner, uses.collect())
                    }
                });
            }
            // Not every row of edits fits the graph.
            let Some(made) = Made::if_it_fits(&edits) else {
                continue;
            };
            lists += 1;
            let short = made.short();
            assert_eq!(
                made.make(&short).as_deref(),
                Ok(&made.list[..]),
                "{edits:?}"
            );
            for _ in 0..20 {
                let mut harmed = short.clone();
                let at = below(harmed.len() as u64) as usize;
                match below(3) {
                    0 => harmed[at] = below(256) as u8,
                    1 => drop(harmed.remove(at)),
                    _ => harmed.insert(at, below(256) as u8),
                }
                // Both ways to read it have to agree, see `Made::make`.
                _ = made.make(&harmed);
            }
        }
        assert!(lists > ROUNDS / 10, "{lists}");
    }
    /// The graph of another commit gives a refusal or another list, which the digest tells.
    #[test]
    fn the_wrong_graph_is_noticed() {
        let (made, other) = (
            Made::of(&every_kind()),
            Made::of(&[Edit::PutNode(7, body(1))]),
        );
        let wrong = make(&made.short(), other.roots, other.fetch());
        assert!(wrong.is_err_and(|e: Error| e == Error::Invalid));
    }
    /// Whatever somebody writes there ends, and never gives the list with another content.
    #[test]
    fn any_other_bytes_are_refused_or_differ() {
        let made = Made::of(&every_kind());
        let short = made.short();
        for len in 0..short.len() {
            assert!(made.make(&short[..len]).is_err());
        }
        for at in 0..short.len() {
            for bit in 0..8 {
                let mut harmed = short.clone();
                harmed[at] ^= 1 << bit;
                if let Ok(list) = made.make(&harmed) {
                    assert!(list != made.list || harmed == short, "{at} {bit}");
                }
            }
        }
    }
    /// A record can be named once. So a few bytes cannot ask for the same long row again and
    /// again, and what is made has at most the bytes of the graph and of the short form.
    #[test]
    fn a_short_list_cannot_ask_for_more_than_there_is() {
        let made = Made::of(&[Edit::PutNode(7, body(70))]);
        let of = |steps: &[(u64, &[u64])], count: u64| {
            let mut out = Out::default();
            out.var(count);
            for (step, vars) in steps {
                out.var(STEPS + step);
                vars.iter().for_each(|v| out.var(*v));
            }
            out.0
        };
        let row = |id: u64, len| (step::SET_ROW, [fold(id), len]);
        let (a, again) = (row(20, 3), row(0, 3));
        assert!(made.make(&of(&[(a.0, &a.1)], 1)).is_ok());
        let twice = of(&[(a.0, &a.1), (again.0, &again.1)], 2);
        assert_eq!(made.make(&twice), Err(Error::Invalid));
        for len in [0, 4, 1 << 40, u64::MAX] {
            let (step, vars) = row(20, len);
            assert!(made.make(&of(&[(step, &vars)], 1)).is_err(), "{len}");
        }
        // More edits than there are, without a step for them.
        assert_eq!(made.make(&of(&[], u64::MAX)), Err(Error::Invalid));
    }
}
