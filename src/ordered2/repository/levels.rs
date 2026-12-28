//! Adding segments to the database, and joining small ones.
//!
//! What a commit adds begins at level 0. When a level has sixteen segments, they
//! become one of the next level in the same transaction. So a repository of many
//! small commits has few segments, and each object is written once for each
//! level.
use super::{
    files::Files,
    seal,
    segments::{Held, Listing, PART},
    sql, Pack,
};
use crate::{
    ordered2::{
        segment::{self, Entry},
        Damage, Failure, Segment,
    },
    pin, Error, Pin,
};
use rusqlite::{params, Transaction};
use std::{collections::HashSet, io::Write};

/// How many segments of one level become one of the next.
const JOINED: usize = 16;
/// A segment that is longer than this is a file of its own. SQLite would write
/// all of it twice, and joining would write it again and again.
pub(super) const LARGEST: usize = 16 << 20;

/// Bytes on their way into parts.
struct Parts<'t> {
    tx: &'t Transaction<'t>,
    next: i64,
    waiting: Vec<u8>,
}
impl Parts<'_> {
    fn write(&mut self, bytes: &[u8]) -> Result<(), Failure> {
        self.waiting.extend(bytes);
        let whole = self.waiting.len() / PART * PART;
        for part in self.waiting[..whole].chunks(PART) {
            self.tx
                .prepare_cached(sql::ADD_PART)?
                .execute(params![self.next, part])?;
            self.next += 1;
        }
        self.waiting.drain(..whole);
        Ok(())
    }
    fn finish(self) -> Result<(), Failure> {
        if !self.waiting.is_empty() {
            let mut add = self.tx.prepare_cached(sql::ADD_PART)?;
            add.execute(params![self.next, self.waiting])?;
        }
        Ok(())
    }
}
fn has(tx: &Transaction<'_>, pin: &Pin) -> Result<bool, Failure> {
    Ok(tx.query_row(sql::HAS_SEGMENT, [pin], |r| r.get(0))?)
}
/// Add a segment of which only the first bytes are ready. The rest is written by
/// `fill`.
fn add(
    tx: &Transaction<'_>,
    level: i64,
    head: &[u8],
    length: usize,
    fill: impl FnOnce(&mut Parts<'_>) -> Result<(), Failure>,
) -> Result<(), Failure> {
    let (objects, start) = segment::measure(head, length)?;
    let pin = pin(&head[..start]);
    if has(tx, &pin)? {
        return Ok(());
    }
    let part: i64 = tx.query_row(sql::NEXT_PART, [], |r| r.get(0))?;
    let mut out = Parts {
        tx,
        next: part,
        waiting: vec![],
    };
    out.write(head)?;
    fill(&mut out)?;
    out.finish()?;
    let row = params![level, pin, length as i64, objects as i64, part];
    tx.execute(sql::ADD_SEGMENT, row)?;
    Ok(())
}
pub(super) fn add_segment(tx: &Transaction<'_>, segment: &Segment) -> Result<(), Failure> {
    let bytes = segment.bytes();
    add(tx, 0, bytes, bytes.len(), |_| Ok(()))
}
/// The file has to be there now. Whoever removes one that is not in use does so
/// inside a write transaction too, see [`super::Repository::discard`].
pub(super) fn add_pack(tx: &Transaction<'_>, pack: &Pack) -> Result<(), Failure> {
    pack.check()?;
    let sizes = [pack.length, pack.objects].map(i64::try_from);
    let [Ok(length), Ok(objects)] = sizes else {
        return Err(Error::Limit.into());
    };
    let row = params![pack.pin, length, objects];
    if tx.execute(sql::ADD_PACK, row)? == 0 {
        // An index says that it is here already. The table has to say it too.
        let is_here: bool = tx.query_row(sql::HAS_PACK, row, |r| r.get(0))?;
        return seal::one_row(usize::from(is_here), Damage::Repository);
    }
    Ok(())
}
/// Remove a segment from the database, with its bytes.
pub(super) fn drop_segment(tx: &Transaction<'_>, held: &Held) -> Result<(), Failure> {
    if let (Some(row), Some((first, end))) = (held.row, held.parts()) {
        // Somebody else may have joined it since it was listed.
        if tx
            .prepare_cached(sql::DROP_SEGMENT)?
            .execute([row.sequence])?
            == 1
        {
            tx.prepare_cached(sql::DROP_PARTS)?.execute([first, end])?;
        }
    }
    Ok(())
}
/// Join what is due, from the lowest level up.
/// The packs that this made are given in `made`, also if this fails.
pub(super) fn settle(
    tx: &Transaction<'_>,
    files: &Files,
    made: &mut Vec<Pack>,
) -> Result<(), Failure> {
    for level in 0.. {
        let all = Listing::read(tx, files, Listing::default(), |_| false)?;
        let is_member = |held: &Held| held.row.is_some_and(|row| row.level == level);
        let mut members: Vec<Held> = all.0.into_iter().filter(is_member).collect();
        // A level gets a segment only from the one below.
        if members.len() < JOINED {
            break;
        }
        // Oldest first, as the objects were made.
        members.reverse();
        join(tx, files, level + 1, &mut members, made)?;
    }
    Ok(())
}
/// Every object of these segments goes into the new one, whoever names it. Each
/// is compared with its digest on the way, so damage is refused and never
/// spreads.
fn join(
    tx: &Transaction<'_>,
    files: &Files,
    level: i64,
    members: &mut [Held],
    made: &mut Vec<Pack>,
) -> Result<(), Failure> {
    let mut seen = HashSet::new();
    let mut objects: Vec<(usize, Entry)> = vec![];
    for (i, held) in members.iter_mut().enumerate() {
        let mut entries = held.entries(tx)?;
        entries.sort_unstable_by_key(|entry| entry.offset);
        let new = entries.into_iter().filter(|entry| seen.insert(entry.pin));
        objects.extend(new.map(|entry| (i, entry)));
    }
    let sizes: Vec<_> = objects
        .iter()
        .map(|(_, entry)| (entry.pin, entry.len))
        .collect();
    let (head, length) = segment::directory(&sizes);
    // One of them can have all of it already.
    if let Some(all) = members.iter().find(|held| held.pin == pin(&head)) {
        let (all, row) = (all.pin, all.row);
        for held in members.iter().filter(|held| held.pin != all) {
            drop_segment(tx, held)?;
        }
        let sequence = row.map(|row| row.sequence);
        tx.execute(sql::RAISE_SEGMENT, params![sequence, level])?;
        return Ok(());
    }
    let mut padded = |i: usize, entry: &Entry| -> Result<Vec<u8>, Failure> {
        let mut bytes = vec![];
        segment::append(&mut bytes, &members[i].body(tx, entry)?)?;
        Ok(bytes)
    };
    if length > LARGEST {
        let pack = files.install(made, |out| {
            out.write_all(&head)?;
            for (i, entry) in &objects {
                out.write_all(&padded(*i, entry)?)?;
            }
            Ok(pin(&head))
        })?;
        for held in members.iter() {
            drop_segment(tx, held)?;
        }
        return add_pack(tx, &pack);
    }
    add(tx, level, &head, length, |out| {
        for (i, entry) in &objects {
            out.write(&padded(*i, entry)?)?;
        }
        Ok(())
    })?;
    for held in members.iter() {
        drop_segment(tx, held)?;
    }
    Ok(())
}
