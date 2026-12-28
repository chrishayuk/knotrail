//! What trials read of a graph, kept from one trial to the next.
//!
//! Someone who tries many changes asks for the same few operations again and
//! again. Everything here follows from the commit and from what the consumer
//! declared under its version, so it changes how much is done and nothing else.
use super::{reach::Reader, Dependence, Operations};
use crate::{
    ordered2::{Checked, Lookups, Maps, Occurrence, Outgoing},
    Error, Id, Pin,
};
use std::{collections::BTreeMap, mem::size_of};

/// The most bytes to keep, about. Whatever has no room is read each time.
const ROOM: usize = 16 << 20;
/// What a map takes for an entry besides its content, about.
const ENTRY: usize = 32;

/// Filled only during a probe, and only for the commit that the session
/// followed when it began.
#[derive(Default)]
pub(super) struct Rows {
    /// None if nothing was ever kept.
    commit: Option<Pin>,
    is_probe: bool,
    room: usize,
    rows: BTreeMap<Id, Known>,
    readers: BTreeMap<Id, Readers>,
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
#[derive(Clone, Copy)]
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
impl Known {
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
        ENTRY + size_of::<Self>() + uses * size_of::<Use>() + self.bytes.len()
    }
    pub fn node(&self) -> Occurrence<'_> {
        Occurrence {
            id: self.id,
            record: self.record.record(&self.bytes[..self.start]),
        }
    }
    /// What the consumer says of the use in a slot, if its row was read.
    pub fn said(&self, slot: usize) -> Option<Said> {
        Some(self.uses.as_ref()?.get(slot)?.said)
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
    /// A probe begins on this commit. What is known of another one goes.
    pub fn begin(&mut self, commit: Pin) {
        if self.commit != Some(commit) {
            *self = Self {
                commit: Some(commit),
                room: ROOM,
                ..Self::default()
            };
        }
        self.is_probe = true;
    }
    /// Keep nothing more. What is there can still be used.
    pub fn end(&mut self) {
        self.is_probe = false;
    }
    fn is_for(&self, commit: Pin) -> bool {
        self.commit == Some(commit)
    }
    /// Whether something about this commit should be kept.
    pub fn keeps(&self, commit: Pin) -> bool {
        self.is_probe && self.is_for(commit)
    }
    /// An occurrence of a commit.
    pub fn get(&self, commit: Pin, id: Id) -> Option<&Known> {
        self.rows.get(&id).filter(|_| self.is_for(commit))
    }
    /// Who reads an occurrence in a commit.
    pub fn readers(&self, commit: Pin, id: Id) -> Option<&Readers> {
        self.readers.get(&id).filter(|_| self.is_for(commit))
    }
    fn take_room(&mut self, size: usize) -> bool {
        let left = self.room.checked_sub(size);
        self.room = left.unwrap_or(self.room);
        left.is_some()
    }
    /// Keep an occurrence of the commit that [`Rows::keeps`] was asked about.
    pub fn keep(&mut self, node: &Occurrence<'_>, row: Option<&[(Outgoing<'_>, Said)]>) {
        let kept = Known::copy(node, row);
        if self.take_room(kept.size()) {
            self.rows.insert(node.id, kept);
        }
    }
    /// The same for everyone who reads one.
    pub fn keep_readers(&mut self, id: Id, readers: Readers) {
        let owners = readers.owners.len() * size_of::<(Id, usize)>();
        let ways = readers.ways.len() * size_of::<Reader>();
        if self.take_room(ENTRY + size_of::<Readers>() + owners + ways) {
            self.readers.insert(id, readers);
        }
    }
}
