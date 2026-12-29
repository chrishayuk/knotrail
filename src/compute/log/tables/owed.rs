//! Which places without a row a call pays for, once the session is opened again.
//!
//! This is only about who pays, and never about what holds. Whatever here is missing or does
//! not fit makes a session charge more, never less. See `docs/dropped-ranges.md`.
use super::{
    doubt,
    ledger::{tallies, tick, Row, Tally},
    sql,
    whole::is_malformed,
    Failed, Known, SessionRow,
};
use crate::{
    compute::{stale::Stale, Operations, Session},
    database::has_table,
    ordered2::{
        sessions,
        wire::{Reader, Writer},
    },
    Error, Id, Pin,
};
use rusqlite::{params, OptionalExtension, Transaction};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};

const TABLE: &str = "knotrail_dropped";
const DOMAIN: &[u8] = b"knotrail.dropped.1";
/// The number of the head among the parts of a session.
const HEAD: i64 = 0;
/// A part has at most so many entries.
const PART: usize = 4096;
/// And ends after one entry in so many, whichever comes first. That follows from the entry
/// alone, so whatever is added in front of others does not change the parts behind it.
const CUT: u64 = 2048;
/// In the number of gaps: only a list can tell what was in doubt, and if there is none, all
/// is charged. v0.9.0 only counts on from there.
pub(super) const LISTED: i64 = 1 << 32;
/// The end of a range that goes on through every tick to come.
const OPEN: u64 = u64::MAX;

/// Places without a row for which a call pays.
#[derive(Default)]
pub(in crate::compute) struct Doubts {
    /// In doubt, because of a change or because nobody asked yet.
    pub in_doubt: Stale,
    /// Lost, and nobody can tell whether there was a result.
    pub owed: Stale,
}
/// What the file says of places without a row.
pub(in crate::compute) enum Owing {
    /// All others had a result.
    Listed(Box<Doubts>),
    /// There was a list, or there should be one, and it does not fit.
    Unknown,
    /// There is no list, and none is needed: whatever had no row was in doubt. If anything was
    /// lost since, nobody can tell that from what was in doubt.
    NoGap,
    /// Only v0.9.0 ever wrote to this file, which knows no list. All without a row had a
    /// result there. **This and [`Self::NoGap`] hold only if all rows are whole and as many as
    /// were counted.** If not, a list can be lost too. See [`super::placed::read`].
    Never,
}
/// One entry: up to which tick, from which one, of which kind, and for which occurrence.
///
/// **They are written in this order.** A range that reaches the last tick has no end, so all
/// that a new tick brings comes last, and the parts before it stay as they are.
type Entry = (u64, u64, u8, Id);
const IN_DOUBT: u8 = 0;
const OWED: u8 = 1;
/// One that is not among those in doubt everywhere, or not among those owed everywhere.
const NOT_IN_DOUBT: u8 = 2;
const NOT_OWED: u8 = 3;

/// The commit of all that are marked everywhere, and how many these are.
type Whole = Option<(Pin, u64)>;
#[derive(PartialEq)]
struct Head {
    /// The last entry of the log that this speaks for.
    last: Pin,
    /// The save.
    turn: i64,
    /// Of those in doubt, and of those owed.
    whole: [Whole; 2],
    entries: u64,
    /// The number of each part and the digest of its content, in the order of entries.
    parts: Vec<(i64, Pin)>,
}
impl Head {
    fn write(&self) -> Vec<u8> {
        let mut w = Writer::new();
        w.raw(&self.last);
        w.u64(self.turn as u64);
        for whole in self.whole {
            w.byte(whole.is_some().into());
            if let Some((commit, count)) = whole {
                w.raw(&commit);
                w.u64(count);
            }
        }
        w.u64(self.entries);
        for (part, digest) in &self.parts {
            w.u64(*part as u64);
            w.raw(digest);
        }
        w.finish()
    }
    fn read(bytes: &[u8]) -> Result<Self, Error> {
        let mut r = Reader::new(bytes);
        let (last, turn) = (r.pin()?, r.u64()? as i64);
        let mut whole = [None; 2];
        for whole in &mut whole {
            *whole = match r.byte()? {
                0 => None,
                1 => Some((r.pin()?, r.u64()?)),
                _ => return Err(Error::Invalid),
            };
        }
        let entries = r.u64()?;
        let mut parts = vec![];
        while !r.is_empty() {
            parts.push((r.u64()? as i64, r.pin()?));
        }
        Ok(Self {
            last,
            turn,
            whole,
            entries,
            parts,
        })
    }
}
fn seal(owner: &Pin, part: i64, content: &[u8]) -> Pin {
    let h = Sha256::new_with_prefix(DOMAIN).chain_update(owner);
    let h = h.chain_update(part.to_le_bytes());
    h.chain_update(content).finalize().into()
}
/// Seven bits in each byte, and the highest says that there is another one.
fn put(bytes: &mut Vec<u8>, mut value: u64) {
    while value >= 0x80 {
        bytes.push(value as u8 | 0x80);
        value >>= 7;
    }
    bytes.push(value as u8);
}
fn take(r: &mut Reader<'_>) -> Result<u64, Error> {
    let mut value = 0;
    for shift in (0..64).step_by(7) {
        let byte = r.byte()?;
        let bits = u64::from(byte & 0x7f);
        // Each number has one form.
        let is_long = bits << shift >> shift != bits || (byte == 0 && shift > 0);
        if is_long {
            break;
        }
        value |= bits << shift;
        if byte < 0x80 {
            return Ok(value);
        }
    }
    Err(Error::Invalid)
}
fn is_cut((_, start, kind, node): &Entry) -> bool {
    let mixed = (node ^ start.rotate_left(32) ^ u64::from(*kind) << 60)
        .wrapping_add(1)
        .wrapping_mul(0x9E37_79B9_7F4A_7C15);
    (mixed ^ mixed >> 29).wrapping_mul(0xBF58_476D_1CE4_E5B9) >> 32 & (CUT - 1) == 0
}
/// Each part can be read alone.
fn parts(entries: &[Entry]) -> Vec<Vec<u8>> {
    let whole = entries.split_inclusive(is_cut);
    whole.flat_map(|e| e.chunks(PART)).map(part_of).collect()
}
/// Each range once, with how many occurrences have it and how far each of them is from the
/// one before.
fn part_of(entries: &[Entry]) -> Vec<u8> {
    let mut part = vec![];
    for alike in entries.chunk_by(|a, b| (a.0, a.1, a.2) == (b.0, b.1, b.2)) {
        let (end, start, kind, _) = alike[0];
        part.push(kind);
        put(&mut part, start);
        // Zero for a range without an end.
        put(&mut part, end.wrapping_add(1));
        put(&mut part, alike.len() as u64);
        let mut last = 0;
        for (.., node) in alike {
            put(&mut part, node - last);
            last = *node;
        }
    }
    part
}
fn entries_of(part: &[u8]) -> Result<Vec<Entry>, Error> {
    let (mut r, mut out) = (Reader::new(part), vec![]);
    while !r.is_empty() {
        let kind = r.byte()?;
        let (start, end) = (take(&mut r)?, take(&mut r)?.wrapping_sub(1));
        let mut node: Id = 0;
        for _ in 0..take(&mut r)? {
            node = node.checked_add(take(&mut r)?).ok_or(Error::Invalid)?;
            out.push((end, start, kind, node));
        }
    }
    Ok(out)
}
/// Every entry in order, those marked everywhere, and how many places in so many ticks that
/// makes, counted from the entries.
fn listed(doubts: &Doubts, ticks: u64) -> (Vec<Entry>, [Whole; 2], [u64; 2]) {
    let (mut entries, mut whole, mut count) = (vec![], [None; 2], [0; 2]);
    let both = [
        (IN_DOUBT, NOT_IN_DOUBT, &doubts.in_doubt),
        (OWED, NOT_OWED, &doubts.owed),
    ];
    for (at, (kind, not, places)) in both.into_iter().enumerate() {
        for (node, start, end) in places.single().filter(|(_, start, _)| *start < ticks) {
            entries.push((end, start, kind, node));
            count[at] += end.min(ticks) - start;
        }
        if let Some((commit, rest, left)) = places.whole() {
            entries.extend(left.map(|node| (OPEN, 0, not, node)));
            whole[at] = Some((commit, rest));
            count[at] += rest * ticks;
        }
    }
    entries.sort_unstable();
    (entries, whole, count)
}
fn head_of(tx: &Transaction<'_>, owner: &Pin) -> Result<Option<Head>, Failed> {
    let mut find = tx.prepare_cached(sql::DROPPED_PART)?;
    let columns = |r: &rusqlite::Row<'_>| Ok((r.get::<_, Vec<u8>>(0)?, r.get::<_, Vec<u8>>(1)?));
    let found = match find.query_row(params![owner, HEAD], columns).optional() {
        // No page is damaged, and what is in the row is of another kind.
        Err(rusqlite::Error::InvalidColumnType(..)) => None,
        found => found?,
    };
    let whole = found.filter(|(content, digest)| seal(owner, HEAD, content)[..] == digest[..]);
    Ok(whole.and_then(|(content, _)| Head::read(&content).ok()))
}
/// Write down for which places without a row a call pays, as the last thing that a save does
/// with a session. This is the save of that turn, and the one before was the other.
///
/// The list is made from the ranges. It is compared with counts that the session keeps in
/// another way, and if they differ, the file says that nothing is known. Returns whether it
/// says more than that.
pub(in crate::compute) fn list<O: Operations>(
    tx: &Transaction<'_>,
    known: &Known,
    session: &Session<O>,
    (before, turn): (i64, i64),
) -> Result<bool, Failed> {
    write(tx, known, session, (before, turn)).map_err(|failed| match is_malformed(&failed) {
        true => Failed::File(format!("the table {TABLE} cannot be read or written")),
        false => failed,
    })
}
fn write<O: Operations>(
    tx: &Transaction<'_>,
    known: &Known,
    session: &Session<O>,
    (before, turn): (i64, i64),
) -> Result<bool, Failed> {
    if !has_table(tx, TABLE)? {
        tx.execute_batch(sql::DROPPED_SCHEMA)?;
    }
    let (state, ticks, owner) = (session.state(), session.ticks(), &known.begin);
    let doubts = Doubts {
        in_doubt: state.stale.without(&state.lost),
        owed: state.lost.owed().clone(),
    };
    let (entries, whole, count) = listed(&doubts, ticks);
    let in_doubt = state
        .stale
        .count(ticks)
        .checked_sub(state.lost.count(ticks));
    let expected = in_doubt.map(|count| [count, state.lost.owed().count(ticks)]);
    let is_right = expected == Some(count);
    debug_assert!(is_right, "{expected:?} {count:?}");
    // What this session wrote last, or found in order when it was opened.
    let is_known = state.dirty.last(before).is_some_and(|last| last.is_listed);
    let old = match is_known {
        true => head_of(tx, owner)?.filter(|head| head.turn == before),
        false => None,
    };
    if old.is_none() {
        tx.prepare_cached(sql::DROP_DROPPED)?.execute([owner])?;
    }
    let last: Option<Pin> = tx
        .prepare_cached(sql::LAST_OF)?
        .query_row([known.id], |r| r.get(0))
        .optional()?;
    let old = old.map_or(vec![], |head| head.parts);
    let mut there: BTreeMap<Pin, i64> = old.iter().map(|(part, digest)| (*digest, *part)).collect();
    let used: BTreeSet<i64> = old.iter().map(|(part, _)| *part).collect();
    let mut free = (HEAD + 1..).filter(|part| !used.contains(part));
    let mut set = tx.prepare_cached(sql::SET_DROPPED)?;
    let mut named = vec![];
    for content in parts(&entries).into_iter().filter(|_| is_right) {
        let digest = Sha256::digest(&content).into();
        let part = match there.remove(&digest) {
            Some(part) => part,
            None => {
                let part = free.next().ok_or(Error::Limit)?;
                set.execute(params![owner, part, content, seal(owner, part, &content)])?;
                part
            }
        };
        named.push((part, digest));
    }
    let kept: BTreeSet<i64> = named.iter().map(|(part, _)| *part).collect();
    let mut drop = tx.prepare_cached(sql::DROP_DROPPED_PART)?;
    for part in used.difference(&kept) {
        drop.execute(params![owner, part])?;
    }
    let content = match (is_right, last) {
        (true, Some(last)) => Head {
            last,
            turn,
            whole,
            entries: entries.len() as u64,
            parts: named,
        }
        .write(),
        // Nothing is known.
        _ => vec![],
    };
    set.execute(params![owner, HEAD, content, seal(owner, HEAD, &content)])?;
    Ok(is_right)
}
/// Say for every session that nothing is known of its places without a row, as after its
/// results were left out. Then nobody restores for nothing what was in doubt.
pub(super) fn unlist(tx: &Transaction<'_>) -> Result<(), Failed> {
    if !sessions::are_kept(tx)? {
        // A repository without sessions has none of their tables.
        return Ok(());
    }
    let owners = {
        let mut find = tx.prepare(sql::OWNERS)?;
        let owners = find.query_map([], |r| r.get(0))?;
        owners.collect::<rusqlite::Result<Vec<Pin>>>()?
    };
    if !owners.is_empty() && !has_table(tx, TABLE)? {
        tx.execute_batch(sql::DROPPED_SCHEMA)?;
    }
    for owner in owners {
        tx.execute(sql::DROP_DROPPED, [owner])?;
        let nothing: &[u8] = &[];
        let head = params![owner, HEAD, nothing, seal(&owner, HEAD, nothing)];
        tx.execute(sql::SET_DROPPED, head)?;
    }
    Ok(())
}
/// Whether the file has a list for a session, whatever it says. If that cannot be read,
/// there was one.
pub(super) fn has_list(tx: &Transaction<'_>, session: i64) -> Result<bool, Failed> {
    if !has_table(tx, TABLE)? {
        return Ok(false);
    }
    let mut find = tx.prepare_cached(sql::HAS_DROPPED)?;
    match find
        .query_row([session], |r| r.get(0))
        .map_err(Failed::from)
    {
        Err(failed) if is_malformed(&failed) => Ok(true),
        found => found,
    }
}
/// What is counted for a session, and what the file says of its places without a row. Never
/// refused because of the table itself: if that cannot be read, nothing is known.
///
/// This reads and checks the list alone and needs no row of a result, so it can come first.
/// Then ask [`Owing::speaks_of`] about each row.
pub(super) fn found(
    tx: &Transaction<'_>,
    known: &Known,
    row: &SessionRow,
) -> Result<(Option<Tally>, Owing), Failed> {
    let counted = match tallies(tx) {
        Err(failed) if is_malformed(&failed) => None,
        counted => counted?.remove(&known.id).flatten(),
    };
    Ok((counted, owing(tx, known, counted, (&row.last, row.ticks))?))
}
/// For the audit: whether a call may be charged for another amount than in a session that
/// never stopped.
pub(super) fn is_unknown(
    tx: &Transaction<'_>,
    known: &Known,
    row: &SessionRow,
) -> Result<bool, Failed> {
    let (_, owing) = found(tx, known, row)?;
    let mut find = tx.prepare_cached(sql::PLACED_OF)?;
    let read = |r: &rusqlite::Row<'_>| Ok((r.get::<_, i64>(6)? as Id, Row::read(r)?));
    let mut ranges = vec![];
    for found in find.query_map([known.id], read)? {
        let (node, row) = found?;
        ranges.push((node, tick(row.first), tick(row.until)));
    }
    Ok(match owing.beside(ranges.into_iter()) {
        Owing::Listed(_) => false,
        Owing::NoGap => false,
        Owing::Unknown | Owing::Never => true,
    })
}
/// Whether only v0.9.0 ever wrote to this file, or an earlier version of this one.
pub(super) fn is_old(tx: &Transaction<'_>) -> Result<bool, Failed> {
    Ok(!has_table(tx, TABLE)? && !has_table(tx, doubt::TABLE)?)
}
fn owing(
    tx: &Transaction<'_>,
    known: &Known,
    counted: Option<Tally>,
    (last, ticks): (&Pin, u64),
) -> Result<Owing, Failed> {
    let has_mark = counted.is_none_or(|tally| tally.gaps & LISTED != 0);
    let has_gap = counted.is_none_or(|tally| tally.gaps != 0);
    let found = match rows_of(tx, &known.begin) {
        Err(failed) if is_malformed(&failed) => return Ok(Owing::Unknown),
        found => found?,
    };
    Ok(match found {
        None if has_mark => Owing::Unknown,
        None if !has_gap => Owing::NoGap,
        // v0.9.0 can have begun its count anew after a list was lost. Its own files have
        // neither table.
        None if !is_old(tx)? => Owing::Unknown,
        None => Owing::Never,
        Some(rows) => {
            let turn = counted.map(|tally| tally.turn);
            let doubts = turn.and_then(|turn| read(&known.begin, &rows, (last, turn, ticks)));
            doubts.map_or(Owing::Unknown, |doubts| Owing::Listed(Box::new(doubts)))
        }
    })
}
type Rows = BTreeMap<i64, (Vec<u8>, Vec<u8>)>;
/// Every row of the session. None if there is none.
fn rows_of(tx: &Transaction<'_>, owner: &Pin) -> Result<Option<Rows>, Failed> {
    if !has_table(tx, TABLE)? {
        return Ok(None);
    }
    let mut find = tx.prepare_cached(sql::DROPPED)?;
    let rows = find.query_map([owner], |r| Ok((r.get(0)?, (r.get(1)?, r.get(2)?))))?;
    let rows = rows.collect::<rusqlite::Result<Rows>>()?;
    Ok(Some(rows).filter(|rows| !rows.is_empty()))
}
/// None if anything at all does not fit.
fn read(owner: &Pin, rows: &Rows, (last, turn, ticks): (&Pin, i64, u64)) -> Option<Doubts> {
    let is_whole = |(part, (content, digest)): (&i64, &(Vec<u8>, Vec<u8>))| {
        seal(owner, *part, content)[..] == digest[..]
    };
    if !rows.iter().all(is_whole) {
        return None;
    }
    let head = Head::read(&rows.get(&HEAD)?.0).ok()?;
    if (&head.last, head.turn, head.parts.len() + 1) != (last, turn, rows.len()) {
        return None;
    }
    let mut entries = vec![];
    for (part, digest) in &head.parts {
        let (content, _) = rows.get(part).filter(|_| *part != HEAD)?;
        let is: Pin = Sha256::digest(content).into();
        entries.extend(entries_of(content).ok().filter(|_| is == *digest)?);
    }
    let is_range = |(end, start, kind, _): &Entry| {
        let is_there = start < end && *start < ticks;
        match *kind {
            IN_DOUBT | OWED => is_there,
            NOT_IN_DOUBT | NOT_OWED => (*start, *end) == (0, OPEN),
            _ => false,
        }
    };
    let is_right = entries.len() as u64 == head.entries
        && entries.is_sorted_by(|one, next| one < next)
        && entries.iter().all(is_range);
    if !is_right {
        return None;
    }
    let of = |kind: u8, not: u8, whole: Whole| {
        let left = entries.iter().filter(|entry| entry.2 == not);
        let left: BTreeSet<Id> = left.map(|entry| entry.3).collect();
        let single = entries.iter().filter(|entry| entry.2 == kind);
        let mut single: Vec<_> = single.map(|entry| (entry.3, entry.1, entry.0)).collect();
        single.sort_unstable();
        // Two of one occurrence that touch would be one.
        let is_apart = |two: &[(Id, u64, u64)]| two[0].0 != two[1].0 || two[0].2 < two[1].1;
        // One that is marked everywhere has no range beside that.
        let is_single = |(node, ..): &(Id, u64, u64)| whole.is_none() || left.contains(node);
        let is_right = single.iter().all(is_single)
            && single.windows(2).all(is_apart)
            && (whole.is_some() || left.is_empty())
            && whole.is_none_or(|(_, count)| count > 0);
        let whole = whole.map(|(commit, count)| (commit, count, left));
        is_right.then(|| Stale::of(whole, single))
    };
    Some(Doubts {
        in_doubt: of(IN_DOUBT, NOT_IN_DOUBT, head.whole[0])?,
        owed: of(OWED, NOT_OWED, head.whole[1])?,
    })
}
impl Owing {
    /// The same if nothing here lies where a row speaks. These are all rows of the session,
    /// also those that nobody has loaded, each with its first tick and the one after its
    /// last.
    pub fn beside(self, mut rows: impl Iterator<Item = (Id, u64, u64)>) -> Self {
        match rows.any(|(node, first, until)| self.speaks_of(node, first, until)) {
            true => Self::Unknown,
            false => self,
        }
    }
    /// Whether the list has an occurrence anywhere from one tick to before another.
    ///
    /// **Asked about every row while they are read, this notices what [`Self::beside`] does.**
    /// That has to be every row of the session, also one that is left out for want of room.
    /// If it is true for any of them, take [`Owing::Unknown`] for all, also for places that
    /// were dealt with before.
    ///
    /// If it is false for a range without a row, all of that is alike: free, or owed if
    /// nothing is known.
    pub fn speaks_of(&self, node: Id, first: u64, until: u64) -> bool {
        match self {
            Self::Listed(doubts) => {
                let both = [&doubts.in_doubt, &doubts.owed];
                both.iter().any(|places| places.meets(node, first, until))
            }
            // Then all places without a row are alike.
            Self::Unknown | Self::NoGap | Self::Never => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const OWNER: Pin = [1; 32];
    const LAST: Pin = [2; 32];
    const TURN: i64 = 7;
    const TICKS: u64 = 3000;

    fn sealed(all: Vec<Vec<u8>>) -> Rows {
        let rows = (0..).zip(all).map(|(n, content)| {
            let digest = seal(&OWNER, n, &content).to_vec();
            (n, (content, digest))
        });
        rows.collect()
    }
    fn rows_of(entries: &[Entry], whole: [Whole; 2]) -> Rows {
        let parts = parts(entries);
        let named = (1..).zip(&parts);
        let head = Head {
            last: LAST,
            turn: TURN,
            whole,
            entries: entries.len() as u64,
            parts: named
                .map(|(n, part)| (n, Sha256::digest(part).into()))
                .collect(),
        };
        sealed([head.write()].into_iter().chain(parts).collect())
    }
    fn examples() -> [Doubts; 3] {
        let single = |from: u64| {
            let start = |n: u64| from + n / 90 * 20;
            let ranges = (0..700).map(|n| (n % 90 * 1000, start(n), start(n) + 9));
            let mut places = Stale::of(None, ranges.collect());
            places.insert(5, 40, OPEN, TICKS);
            places
        };
        let mut everywhere = Stale::everywhere([9; 32], 50);
        everywhere.announce(1000);
        everywhere.remove((17, 3), TICKS);
        [
            Doubts::default(),
            Doubts {
                in_doubt: single(0),
                owed: single(10),
            },
            Doubts {
                in_doubt: everywhere,
                owed: single(10),
            },
        ]
    }
    #[test]
    fn a_list_says_what_was_written_and_nothing_if_any_byte_is_another() {
        for doubts in examples() {
            let before = listed(&doubts, TICKS);
            let counted = [&doubts.in_doubt, &doubts.owed].map(|places| places.count(TICKS));
            assert_eq!(before.2, counted);
            let rows = rows_of(&before.0, before.1);
            let read_as = |rows: &Rows, at| read(&OWNER, rows, at);
            let found = read_as(&rows, (&LAST, TURN, TICKS)).unwrap();
            assert!(listed(&found, TICKS) == before);

            assert!(read_as(&rows, (&OWNER, TURN, TICKS)).is_none());
            assert!(read_as(&rows, (&LAST, TURN + 1, TICKS)).is_none());
            assert!(read(&LAST, &rows, (&LAST, TURN, TICKS)).is_none());
            for part in rows.keys() {
                let mut less = rows.clone();
                less.remove(part);
                assert!(read_as(&less, (&LAST, TURN, TICKS)).is_none());
                let len = rows[part].0.len();
                for at in (0..len).step_by(1 + len / 300) {
                    let mut other = rows.clone();
                    other.get_mut(part).unwrap().0[at] ^= 1;
                    assert!(read_as(&other, (&LAST, TURN, TICKS)).is_none());
                }
            }
        }
    }
    /// The digests are right, and what they cover contradicts itself.
    #[test]
    fn ranges_out_of_order_say_nothing() {
        let right = [(5, 0, IN_DOUBT, 1), (6, 5, OWED, 1), (9, 6, IN_DOUBT, 1)];
        let wrong = [
            vec![right[1], right[0], right[2]],
            vec![right[0], right[0]],
            vec![(6, 0, IN_DOUBT, 1), right[2]],
            vec![(7, 0, IN_DOUBT, 1), right[2]],
            vec![(5, 5, IN_DOUBT, 1)],
            vec![(OPEN, TICKS, IN_DOUBT, 1)],
            vec![(OPEN, 0, NOT_IN_DOUBT, 1)],
            vec![(5, 0, 4, 1)],
        ];
        let is_read = |entries: &[Entry]| {
            let rows = rows_of(entries, [None; 2]);
            read(&OWNER, &rows, (&LAST, TURN, TICKS)).is_some()
        };
        assert!(is_read(&right));
        assert!(wrong.iter().all(|entries| !is_read(entries)));
    }
    /// A place in the list has no row. If one speaks for it, the list is not for these rows.
    #[test]
    fn a_list_that_meets_a_row_says_nothing() {
        let [_, single, everywhere] = examples();
        let beside = |doubts, row| Owing::Listed(Box::new(doubts)).beside([row].into_iter());
        assert!(matches!(beside(single, (6, 0, 40)), Owing::Listed(_)));
        assert!(matches!(beside(everywhere, (3, 17, 18)), Owing::Listed(_)));
        assert!(!Owing::Unknown.speaks_of(3, 0, OPEN) && !Owing::Never.speaks_of(3, 0, OPEN));
        for doubts in examples().into_iter().skip(1) {
            let row = match doubts.in_doubt.listed_in() {
                Some(_) => (4, 0, 1),
                None => (5, 39, 41),
            };
            assert!(matches!(beside(doubts, row), Owing::Unknown));
        }
    }
}
