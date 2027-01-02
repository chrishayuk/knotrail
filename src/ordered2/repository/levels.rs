//! Adding segments to the database, and joining small ones.
//!
//! What a commit adds begins at level 0. When a level has sixteen segments, they
//! become one of the next level in the same transaction. So a repository of many
//! small commits has few segments, and each object is written once for each
//! level.
use super::{
    files::Files,
    seal,
    segments::{as_damage, if_taken, Exact, Held, Listing, PART},
    sql, Pack,
};
use crate::{
    ordered2::{
        segment::{self, Entry},
        Damage, Failure, Segment,
    },
    pin, Error, Pin,
};
use rusqlite::{params, OptionalExtension, Transaction};
use std::{collections::HashSet, io::Write};

/// How many segments of one level become one of the next.
pub(super) const JOINED: usize = 16;
/// A segment that is longer than this is a file of its own. SQLite would write
/// all of it twice, and joining would write it again and again.
pub(super) const LARGEST: usize = 16 << 20;

/// Bytes on their way into parts.
pub(super) struct Parts<'t> {
    tx: &'t Transaction<'t>,
    next: i64,
    waiting: Vec<u8>,
}
impl Parts<'_> {
    fn write(&mut self, bytes: &[u8]) -> Result<(), Failure> {
        self.waiting.extend(bytes);
        let whole = self.waiting.len() / PART * PART;
        for part in self.waiting[..whole].chunks(PART) {
            add_part(self.tx, self.next, part)?;
            self.next += 1;
        }
        self.waiting.drain(..whole);
        Ok(())
    }
    fn finish(self) -> Result<(), Failure> {
        match self.waiting.is_empty() {
            true => Ok(()),
            false => add_part(self.tx, self.next, &self.waiting),
        }
    }
}
/// Whoever reads it searches for its number. So does this, before it is acknowledged. That
/// is a second line: [`Listing::next`] gives only a number behind the last row, which a
/// search finds.
fn add_part(tx: &Transaction<'_>, number: i64, part: &[u8]) -> Result<(), Failure> {
    let row = params![number, part];
    let mut add = tx.prepare_cached(sql::ADD_PART)?;
    add.execute(row).map_err(if_taken)?;
    let mut is_part = tx.prepare_cached(sql::IS_PART)?;
    let is_there = is_part.query_row(row, |r| r.get(0)).optional()?;
    seal::one_row(usize::from(is_there == Some(true)), Damage::Segments)
}
fn has(tx: &Transaction<'_>, pin: &Pin) -> Result<bool, Failure> {
    Ok(tx.query_row(sql::HAS_SEGMENT, [pin], |r| r.get(0))?)
}
/// Add a segment of which only the first bytes are ready. The rest is written by
/// `fill`.
pub(super) fn add(
    tx: &Transaction<'_>,
    level: i64,
    head: &[u8],
    length: usize,
    fill: impl FnOnce(&mut Parts<'_>) -> Result<(), Failure>,
) -> Result<(), Failure> {
    #[cfg(feature = "dense")]
    let (objects, start) = super::changes::measure(head, length)?;
    #[cfg(not(feature = "dense"))]
    let (objects, start) = segment::measure(head, length)?;
    let pin = pin(&head[..start]);
    if has(tx, &pin)? {
        return Ok(());
    }
    // SQLite would number them by the last row of the last page, whatever that is.
    let (sequence, part) = Listing::to_write(tx)?.next(tx)?;
    let mut out = Parts {
        tx,
        next: part,
        waiting: vec![],
    };
    out.write(head)?;
    fill(&mut out)?;
    out.finish()?;
    let row = params![sequence, level, pin, length as i64, objects as i64, part];
    tx.execute(sql::ADD_SEGMENT, row).map_err(if_taken)?;
    // A second line: the numbers were in order, and this one is above all of them.
    let newest = Listing::to_write(tx)?.0.into_iter().next();
    let is_there = newest.is_some_and(|held| held.pin == pin);
    seal::one_row(usize::from(is_there), Damage::Segments)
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
/// Remove a segment from the database, with its bytes: this row and these parts, or
/// nothing. The caller has listed it in the same transaction.
pub(super) fn drop_segment(tx: &Transaction<'_>, held: &Held, _: &Exact) -> Result<(), Failure> {
    if let (Some(row), Some((first, end))) = (held.row, held.parts()) {
        // The number alone would do, since [`Listing::to_write`] lets no two have one. The
        // rest is a second line.
        let dropped = tx.prepare_cached(sql::DROP_SEGMENT)?.execute(params![
            row.sequence,
            held.pin,
            row.part
        ])?;
        seal::one_row(dropped, Damage::Segments)?;
        let mut drop = tx.prepare_cached(sql::DROP_PART)?;
        for part in first..end {
            seal::one_row(drop.execute([part])?, Damage::Segments)?;
        }
    }
    Ok(())
}
/// Join what is due, from the lowest level up.
/// The packs that this made are given in `made`, also if this fails. All parts are
/// checked before the first join, unless the caller has done it.
pub(super) fn settle(
    tx: &Transaction<'_>,
    files: &Files,
    mut exact: Option<Exact>,
    made: &mut Vec<Pack>,
) -> Result<(), Failure> {
    for level in 0.. {
        let all = Listing::to_write(tx)?;
        // A level gets a segment only from the one below.
        if all.level(level).count() < JOINED {
            break;
        }
        let exact = match &mut exact {
            Some(exact) => exact,
            none => none.insert(all.check_parts(tx)?),
        };
        let is_member = |held: &Held| held.row.is_some_and(|row| row.level == level);
        let mut members: Vec<Held> = all.0.into_iter().filter(is_member).collect();
        // Oldest first, as the objects were made.
        members.reverse();
        #[cfg(feature = "dense")]
        if members.iter().any(|held| held.is_changed) {
            let pins: Vec<Pin> = members.iter().map(|held| held.pin).collect();
            super::changes::join(tx, files, level + 1, (&pins, exact), made).map_err(as_damage)?;
            continue;
        }
        join(tx, files, level + 1, (&mut members, exact), made).map_err(as_damage)?;
    }
    Ok(())
}
/// Keep the one of these that has this pin, at another level, and drop the others. Whether
/// there is one.
pub(super) fn raise<'h>(
    tx: &Transaction<'_>,
    members: impl Iterator<Item = &'h Held> + Clone,
    all: &Pin,
    (level, exact): (i64, &Exact),
) -> Result<bool, Failure> {
    let Some(kept) = members.clone().find(|held| held.pin == *all) else {
        return Ok(false);
    };
    let sequence = kept.row.map(|row| row.sequence);
    for held in members.filter(|held| held.pin != *all) {
        drop_segment(tx, held, exact)?;
    }
    // A second line: it was listed in this transaction, and not dropped above.
    let raised = tx.execute(sql::RAISE_SEGMENT, params![sequence, all, level])?;
    seal::one_row(raised, Damage::Segments)?;
    Ok(true)
}
/// Every object of these segments goes into the new one, whoever names it. Each
/// is compared with its digest on the way, so damage is refused and never
/// spreads.
fn join(
    tx: &Transaction<'_>,
    files: &Files,
    level: i64,
    (members, exact): (&mut [Held], &Exact),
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
    if raise(tx, members.iter(), &pin(&head), (level, exact))? {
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
            drop_segment(tx, held, exact)?;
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
        drop_segment(tx, held, exact)?;
    }
    Ok(())
}
