//! What a session read of its graph, kept for the next call.
//!
//! Someone who tries many changes or observes tick after tick asks for the same
//! operations again and again, on commits that differ little. Everything here
//! follows from the commits and from what the consumer declared under its version,
//! so it changes how much is done and nothing else.
use super::{
    reach::{Difference, Reader},
    Dependence, Operations,
};
use crate::{
    ordered2::{Checked, Graph, Lookups, Maps, Occurrence, Outgoing},
    Error, Id, Pin,
};
use std::{collections::BTreeMap, mem::size_of};

/// The most bytes to keep, about. Whatever has no room is read each time.
const ROOM: usize = 16 << 20;
/// What a map takes for an entry besides its content, about.
const ENTRY: usize = 32;
/// With less room than this nothing is offered any more, since most of it would be
/// read for nothing.
const LEAST: usize = ENTRY + size_of::<Known>() + 64;

/// Filled only for the commit of the next tick, by a probe and by calls outside of
/// one. While a probe changes the graph, nothing is added.
#[derive(Default)]
pub(super) struct Rows {
    /// None if nothing was ever kept.
    commit: Option<Pin>,
    is_open: bool,
    room: usize,
    rows: BTreeMap<Id, Known>,
    readers: BTreeMap<Id, Readers>,
    past: Past,
}
/// Commits from before that one, and what of them still holds. Ticks of one graph
/// that learns run on many commits, which differ little.
#[derive(Default)]
struct Past {
    /// How many commits there were, and which one each was.
    now: u64,
    commits: BTreeMap<Pin, u64>,
    /// The last commit in which something about an occurrence became different.
    touched: BTreeMap<Id, u64>,
}
/// How many commits to know at most. An older one is read each time.
const COMMITS: usize = 64;
/// How many differences between them to know at most.
const TOUCHED: usize = 1 << 16;
impl Past {
    fn advance(&mut self, before: Pin) {
        self.commits.insert(before, self.now);
        self.now += 1;
        if self.touched.len() > TOUCHED {
            self.commits.clear();
        }
        if self.commits.len() > COMMITS {
            let oldest = self.commits.iter().min_by_key(|(_, at)| **at);
            if let Some(pin) = oldest.map(|(pin, _)| *pin) {
                self.commits.remove(&pin);
            }
        }
        // What was the same in all of them needs no entry.
        let oldest = self.commits.values().min().copied().unwrap_or(self.now);
        self.touched.retain(|_, at| *at > oldest);
    }
    fn touch(&mut self, id: Id) {
        self.touched.insert(id, self.now);
    }
    /// Whether what holds for an occurrence now held in that commit, too.
    fn holds(&self, commit: Pin, id: Id) -> bool {
        let is_since = |at: &u64| self.touched.get(&id).is_none_or(|touched| touched <= at);
        self.commits.get(&commit).is_some_and(is_since)
    }
}
/// An occurrence, and its row if that was read.
pub(super) struct Known {
    id: Id,
    record: Checked,
    uses: Option<Box<[Use]>>,
    /// The record, and then that of each use.
    bytes: Box<[u8]>,
    /// Where the first use begins.
    start: usize,
}
struct Use {
    id: Id,
    target: Id,
    port: u32,
    weight: f64,
    record: Checked,
    end: usize,
    said: Said,
}
/// What the consumer says of a use.
#[derive(Clone, Copy, PartialEq)]
pub(super) struct Said {
    pub delay: u64,
    pub dependence: Dependence,
}
impl Said {
    pub fn of<'g, O: Operations>(
        ops: &O,
        graph: &Lookups<'g>,
        edge: &Outgoing<'g>,
    ) -> Result<Self, Error> {
        let target = graph.node(edge.target)?;
        Ok(Self {
            delay: ops.delay(edge),
            dependence: ops.dependence(edge, &target),
        })
    }
    pub fn reader(&self, id: Id) -> Reader {
        Reader {
            id,
            delay: self.delay,
            is_told: self.dependence == Dependence::History,
        }
    }
}
/// Everyone who reads an occurrence.
pub(super) struct Readers {
    /// How many uses of it there are.
    pub uses: usize,
    /// Each owner of one, and the length of its row, by ID.
    pub owners: Box<[(Id, usize)]>,
    /// Each way to read it once, in order.
    pub ways: Box<[Reader]>,
}
impl Readers {
    fn size(&self) -> usize {
        let owners = self.owners.len() * size_of::<(Id, usize)>();
        let ways = self.ways.len() * size_of::<Reader>();
        ENTRY + size_of::<Self>() + owners + ways
    }
}
impl Known {
    /// Ask the consumer once more about the uses of an occurrence. Returns whether
    /// it may say something else than before.
    fn ask_again<O: Operations>(
        &mut self,
        ops: &O,
        graph: &Lookups<'_>,
        target: Id,
    ) -> Result<bool, Error> {
        let node = graph.node(target)?;
        let Some(uses) = self.uses() else {
            return Ok(true);
        };
        let to_it = uses.filter(|edge| edge.target == target);
        let said: Vec<(usize, Said)> = to_it
            .map(|edge| {
                let said = Said {
                    delay: ops.delay(&edge),
                    dependence: ops.dependence(&edge, &node),
                };
                (edge.slot, said)
            })
            .collect();
        let mut is_new = false;
        for (slot, said) in said {
            if let Some(used) = self.uses.as_mut().and_then(|uses| uses.get_mut(slot)) {
                is_new |= used.said != said;
                used.said = said;
            }
        }
        Ok(is_new)
    }
    /// Copy an occurrence, and its row with what the consumer says of each use.
    fn copy(node: &Occurrence<'_>, row: Option<&[(Outgoing<'_>, Said)]>) -> Self {
        let own = node.record.as_bytes();
        let uses = || row.into_iter().flatten();
        let size = uses().map(|(edge, _)| edge.record.as_bytes().len());
        let mut bytes = Vec::with_capacity(own.len() + size.sum::<usize>());
        bytes.extend_from_slice(own);
        let start = bytes.len();
        let mut copy = |(edge, said): &(Outgoing<'_>, Said)| {
            bytes.extend_from_slice(edge.record.as_bytes());
            Use {
                id: edge.id,
                target: edge.target,
                port: edge.port,
                weight: edge.weight,
                record: edge.record.checked(),
                end: bytes.len(),
                said: *said,
            }
        };
        let uses = row.map(|row| row.iter().map(&mut copy).collect());
        Self {
            id: node.id,
            record: node.record.checked(),
            uses,
            bytes: bytes.into(),
            start,
        }
    }
    fn size(&self) -> usize {
        let uses = self.uses.as_ref().map_or(0, |uses| uses.len());
        Self::size_with(uses, self.bytes.len())
    }
    /// What [`Known::size`] will be of a copy.
    fn size_for(node: &Occurrence<'_>, row: Option<&[(Outgoing<'_>, Said)]>) -> usize {
        let row = row.unwrap_or_default();
        let uses = row.iter().map(|(edge, _)| edge.record.as_bytes().len());
        let bytes = node.record.as_bytes().len() + uses.sum::<usize>();
        Self::size_with(row.len(), bytes)
    }
    fn size_with(uses: usize, bytes: usize) -> usize {
        ENTRY + size_of::<Self>() + uses * size_of::<Use>() + bytes
    }
    pub fn node(&self) -> Occurrence<'_> {
        Occurrence {
            id: self.id,
            record: self.record.record(&self.bytes[..self.start]),
        }
    }
    /// How it reads an occurrence, and the length of its row, if that was read.
    pub fn reading(&self, target: Id) -> Option<(usize, impl Iterator<Item = Reader> + '_)> {
        let uses = self.uses.as_ref()?;
        let to_it = uses.iter().filter(move |used| used.target == target);
        Some((uses.len(), to_it.map(|used| used.said.reader(self.id))))
    }
    /// What the consumer says of the use in a slot, if its row was read.
    pub fn said(&self, slot: usize) -> Option<Said> {
        Some(self.uses.as_ref()?.get(slot)?.said)
    }
    /// The target of each use with what the consumer says of it.
    pub fn told(&self) -> Option<impl ExactSizeIterator<Item = (Id, Said)> + '_> {
        let uses = self.uses.as_ref()?.iter();
        Some(uses.map(|used| (used.target, used.said)))
    }
    /// Its uses in slot order, if its row was read.
    pub fn uses(&self) -> Option<impl ExactSizeIterator<Item = Outgoing<'_>>> {
        let mut start = self.start;
        let uses = self.uses.as_ref()?.iter().enumerate();
        Some(uses.map(move |(slot, used)| {
            let bytes = &self.bytes[start..used.end];
            start = used.end;
            Outgoing {
                id: used.id,
                owner: self.id,
                slot,
                target: used.target,
                port: used.port,
                weight: used.weight,
                record: used.record.record(bytes),
            }
        }))
    }
}
impl Rows {
    /// A call or a probe begins on this commit. What is known goes, unless the last
    /// call ended on it.
    pub fn begin(&mut self, commit: Pin) {
        if self.commit != Some(commit) {
            *self = Self {
                commit: Some(commit),
                room: ROOM,
                ..Self::default()
            };
        }
        self.is_open = true;
    }
    /// Keep nothing more. What is there can still be used.
    pub fn end(&mut self) {
        self.is_open = false;
    }
    /// Go on with another commit. What the two declare alike stays, and the rest
    /// goes. If something cannot be read or the consumer panics, all of it goes.
    pub fn advance<'g, O: Operations>(
        &mut self,
        ops: &O,
        before: &Graph<'g>,
        after: &Lookups<'g>,
        difference: &Difference,
    ) {
        if !(self.is_open && self.is_for(before.commit())) {
            return;
        }
        // Until the last answer of the consumer is there, these are the rows of no
        // commit. If it panics they are lost, and read again.
        let mut rows = std::mem::take(self);
        if rows.move_on(ops, before, after, difference).is_ok() {
            rows.commit = Some(after.graph().commit());
            *self = rows;
        }
    }
    fn move_on<'g, O: Operations>(
        &mut self,
        ops: &O,
        before: &Graph<'g>,
        after: &Lookups<'g>,
        difference: &Difference,
    ) -> Result<(), Error> {
        let Difference {
            changed,
            rewritten,
            removed,
        } = difference;
        self.past.advance(before.commit());
        // Whoever read something with another declaration may depend on it
        // in another way.
        for id in rewritten {
            self.forget_readers(*id);
            if !before.contains(*id)? {
                continue;
            }
            for reader in before.consumers(*id)? {
                if changed.contains(&reader.owner) || removed.contains(&reader.owner) {
                    continue;
                }
                let is_new = match self.rows.get_mut(&reader.owner) {
                    Some(row) => row.ask_again(ops, after, *id)?,
                    None => true,
                };
                if is_new {
                    self.past.touch(reader.owner);
                }
            }
        }
        for id in changed.iter().chain(removed) {
            self.past.touch(*id);
            if let Some(row) = self.rows.remove(id) {
                self.room += row.size();
            }
            for graph in [before, after.graph()] {
                if graph.contains(*id)? {
                    for edge in graph.row(*id)?.uses() {
                        self.forget_readers(edge.target);
                    }
                }
            }
        }
        Ok(())
    }
    fn forget_readers(&mut self, id: Id) {
        self.past.touch(id);
        if let Some(readers) = self.readers.remove(&id) {
            self.room += readers.size();
        }
    }
    /// Whether what is known of an occurrence holds in a commit.
    fn holds(&self, commit: Pin, id: Id) -> bool {
        self.is_for(commit) || self.past.holds(commit, id)
    }
    fn is_for(&self, commit: Pin) -> bool {
        self.commit == Some(commit)
    }
    /// Whether something about this commit should be kept.
    pub fn keeps(&self, commit: Pin) -> bool {
        self.room >= LEAST && self.is_open && self.is_for(commit)
    }
    /// An occurrence of a commit.
    pub fn get(&self, commit: Pin, id: Id) -> Option<&Known> {
        self.rows.get(&id).filter(|_| self.holds(commit, id))
    }
    /// Who reads an occurrence in a commit.
    pub fn readers(&self, commit: Pin, id: Id) -> Option<&Readers> {
        self.readers.get(&id).filter(|_| self.holds(commit, id))
    }
    fn take_room(&mut self, size: usize) -> bool {
        let left = self.room.checked_sub(size);
        self.room = left.unwrap_or(self.room);
        left.is_some()
    }
    /// Keep an occurrence with its row, if this is the commit to keep and there is
    /// room. What cannot be read is left to whoever needs it.
    pub fn learn<O: Operations>(&mut self, ops: &O, graph: &Lookups<'_>, id: Id) {
        let commit = graph.graph().commit();
        let is_whole = |known: &Known| known.uses.is_some();
        if !self.keeps(commit) || self.get(commit, id).is_some_and(is_whole) {
            return;
        }
        let (Ok(node), Ok(row)) = (graph.node(id), graph.complete_row(id)) else {
            return;
        };
        let uses = row.uses().iter();
        let said = uses.map(|edge| Ok((*edge, Said::of(ops, graph, edge)?)));
        if let Ok(said) = said.collect::<Result<Vec<_>, Error>>() {
            self.keep(&node, Some(&said));
        }
    }
    /// Keep an occurrence of the commit that [`Rows::keeps`] was asked about.
    pub fn keep(&mut self, node: &Occurrence<'_>, row: Option<&[(Outgoing<'_>, Said)]>) {
        // Copying what has no room would cost more than keeping nothing.
        if !self.take_room(Known::size_for(node, row)) {
            return;
        }
        if let Some(old) = self.rows.insert(node.id, Known::copy(node, row)) {
            self.room += old.size();
        }
    }
    /// The same for everyone who reads one.
    pub fn keep_readers(&mut self, id: Id, readers: Readers) {
        if self.take_room(readers.size()) {
            self.readers.insert(id, readers);
        }
    }
}
