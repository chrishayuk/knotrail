//! Keys and values of the declared index.
use crate::{
    compute::{topics::Declared, Topic},
    ordered2::{
        tree::{Key, Shape},
        wire::{Reader, Writer, WORD},
    },
    Error, Id,
};
use std::collections::BTreeSet;

/// Occurrence to what it declares. Only for those that declare anything.
pub(super) const ENTRIES: Shape = Shape {
    tag: b'D',
    width: 1,
};
/// Words of a key that begins with a topic.
pub(super) const LONG: usize = 6;
pub(super) const TOPICS: Shape<LONG> = Shape {
    tag: b'T',
    width: LONG,
};
/// Readers of earlier ticks, those with the longest delay first.
pub(super) const DELAYS: Shape = Shape {
    tag: b'L',
    width: 2,
};
/// How an occurrence is related to a topic.
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(u64)]
pub(in crate::compute) enum Side {
    /// It is found there.
    Had,
    /// It depends on what is found there.
    Watched,
    /// It can edit the graph. That has no topic.
    Edits,
}
/// Says that editors were asked for, also if there are none. No occurrence has
/// the ID zero.
pub(super) const EDITORS_ASKED: Id = 0;

pub(super) fn entry_key(id: Id) -> Key {
    [id, 0, 0]
}
pub(super) fn topic_key(topic: &Topic, side: Side, id: Id) -> Key<LONG> {
    let mut key = [0; LONG];
    let (words, _) = topic.as_bytes().as_chunks::<WORD>();
    for (word, bytes) in key.iter_mut().zip(words) {
        *word = u64::from_le_bytes(*bytes);
    }
    key[LONG - 2] = side as u64;
    key[LONG - 1] = id;
    key
}
pub(super) fn editor_key(id: Id) -> Key<LONG> {
    let mut key = [0; LONG];
    (key[LONG - 2], key[LONG - 1]) = (Side::Edits as u64, id);
    key
}
pub(super) fn delay_key(delay: u64, id: Id) -> Key {
    [u64::MAX - delay, id, 0]
}
/// The delay, then the topics of both sides if there are any, and then a one for
/// an editor.
pub(super) fn encode(declared: &Declared) -> Result<Vec<u8>, Error> {
    let mut w = Writer::new();
    w.u64(declared.delay);
    if !declared.topics.is_empty() || !declared.watches.is_empty() {
        w.u32(u32::try_from(declared.topics.len()).map_err(|_| Error::Limit)?);
        let topics = declared.topics.iter().chain(&declared.watches);
        topics.for_each(|topic| w.raw(topic.as_bytes()));
    }
    if declared.is_editor {
        w.raw(&[1]);
    }
    Ok(w.finish())
}
pub(super) fn decode(bytes: &[u8]) -> Result<Declared, Error> {
    let mut r = Reader::new(bytes);
    let mut declared = Declared {
        delay: r.u64()?,
        ..Declared::default()
    };
    if r.rest().len() > 1 {
        let had = r.u32()?;
        for _ in 0..had {
            add(&mut declared.topics, &mut r)?;
        }
        while r.rest().len() > 1 {
            add(&mut declared.watches, &mut r)?;
        }
    }
    declared.is_editor = r.rest() == [1];
    // Nothing else says the same, so equal declarations have equal bytes.
    (declared != Declared::default() && encode(&declared)? == bytes)
        .then_some(declared)
        .ok_or(Error::Invalid)
}
fn add(topics: &mut BTreeSet<Topic>, r: &mut Reader<'_>) -> Result<(), Error> {
    topics.insert(Topic::from_bytes(r.pin()?));
    Ok(())
}
