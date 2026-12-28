//! Which places without a row a call pays for, once the session is opened again.
//!
//! This is only about who pays, and never about what holds. Whatever here is missing or does
//! not fit makes a session charge more, never less. See `docs/dropped-ranges.md`.
use super::{
    ledger::{tallies, tick, Row, Tally},
    sql,
    whole::is_malformed,
    Failed, Known, SessionRow,
};
use crate::{
    compute::{stale::Stale, Operations, Session},
    database::has_table,
    ordered2::wire::{Reader, Writer},
    Error, Id, Pin,
};
use rusqlite::{params, OptionalExtension, Transaction};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};

const TABLE: &str = "knotrail_dropped";
const DOMAIN: &[u8] = b"knotrail.dropped.1";
/// The number of the head among the parts of a session.
const HEAD: i64 = 0;
/// A part ends with the entry that makes it longer than this.
const PART: usize = 4000;
/// And after one entry in so many, whichever comes first. That follows from the entry alone,
/// so whatever is added in front of others does not change the parts behind it.
const CUT: u64 = 256;
/// In the number of gaps: whoever wrote it left a list behind. v0.9.0 only counts on from
/// there.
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
    /// Only v0.9.0 ever saved this, which knows no list.
    Never,
}
/// One entry: of which kind, for which occurrence, and from which tick to which.
type Entry = (u8, Id, u64, u64);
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
fn is_cut((kind, node, start, _): &Entry) -> bool {
    let mixed = (node ^ start.rotate_left(32) ^ u64::from(*kind) << 60)
        .wrapping_add(1)
        .wrapping_mul(0x9E37_79B9_7F4A_7C15);
    (mixed ^ mixed >> 29).wrapping_mul(0xBF58_476D_1CE4_E5B9) >> 32 & (CUT - 1) == 0
}
fn parts(entries: &[Entry]) -> Vec<Vec<u8>> {
    let (mut parts, mut part) = (vec![], vec![]);
    for entry @ (kind, node, start, end) in entries {
        part.push(*kind);
        put(&mut part, *node);
        put(&mut part, *start);
        // Zero for a range without an end.
        put(&mut part, end.wrapping_add(1));
        if part.len() >= PART || is_cut(entry) {
            parts.push(std::mem::take(&mut part));
        }
    }
    parts.extend(Some(part).filter(|part| !part.is_empty()));
    parts
}
fn entries_of(part: &[u8]) -> Result<Vec<Entry>, Error> {
    let (mut r, mut out) = (Reader::new(part), vec![]);
    while !r.is_empty() {
        let kind = r.byte()?;
        let entry = (kind, take(&mut r)?, take(&mut r)?, take(&mut r)?);
        out.push((entry.0, entry.1, entry.2, entry.3.wrapping_sub(1)));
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
            entries.push((kind, node, start, end));
            count[at] += end.min(ticks) - start;
        }
        if let Some((commit, rest, left)) = places.whole() {
            entries.extend(left.map(|node| (not, node, 0, OPEN)));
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
#[allow(dead_code)] // For the recovery, which comes with another change.
pub(crate) fn unlist(tx: &Transaction<'_>) -> Result<(), Failed> {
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
    let (counted, owing) = found(tx, known, row)?;
    let mut find = tx.prepare_cached(sql::PLACED_OF)?;
    let read = |r: &rusqlite::Row<'_>| Ok((r.get::<_, i64>(6)? as Id, Row::read(r)?));
    let mut ranges = vec![];
    for found in find.query_map([known.id], read)? {
        let (node, row) = found?;
        ranges.push((node, tick(row.first), tick(row.until)));
    }
    Ok(match owing.beside(ranges.into_iter()) {
        Owing::Listed(_) => false,
        Owing::Unknown => true,
        Owing::Never => counted.is_none_or(|tally| tally.gaps != 0),
    })
}
fn owing(
    tx: &Transaction<'_>,
    known: &Known,
    counted: Option<Tally>,
    (last, ticks): (&Pin, u64),
) -> Result<Owing, Failed> {
    let has_mark = counted.is_none_or(|tally| tally.gaps & LISTED != 0);
    let found = match rows_of(tx, &known.begin) {
        Err(failed) if is_malformed(&failed) => return Ok(Owing::Unknown),
        found => found?,
    };
    Ok(match found {
        None if has_mark => Owing::Unknown,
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
    let follows = |two: &[Entry]| {
        let [(kind, node, _, end), (other, next, start, _)] = [two[0], two[1]];
        // Two that touch would be one.
        (kind, node) < (other, next) || (kind, node) == (other, next) && end < start
    };
    let is_range = |(kind, _, start, end): &Entry| {
        let is_there = start < end && *start < ticks;
        match *kind {
            IN_DOUBT | OWED => is_there,
            NOT_IN_DOUBT | NOT_OWED => (*start, *end) == (0, OPEN),
            _ => false,
        }
    };
    let is_right = entries.len() as u64 == head.entries
        && entries.windows(2).all(follows)
        && entries.iter().all(is_range);
    if !is_right {
        return None;
    }
    let of = |kind: u8, not: u8, whole: Whole| {
        let left = entries.iter().filter(|entry| entry.0 == not);
        let left: BTreeSet<Id> = left.map(|entry| entry.1).collect();
        let single = entries.iter().filter(|entry| entry.0 == kind);
        let single: Vec<_> = single.map(|entry| (entry.1, entry.2, entry.3)).collect();
        // One that is marked everywhere has no range beside that.
        let is_single = |(node, ..): &(Id, u64, u64)| whole.is_none() || left.contains(node);
        let is_right = single.iter().all(is_single)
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
        let Self::Listed(doubts) = self else {
            return self;
        };
        let both = [&doubts.in_doubt, &doubts.owed];
        match rows.any(|(node, first, until)| both.iter().any(|p| p.meets(node, first, until))) {
            true => Self::Unknown,
            false => Self::Listed(doubts),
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
        let right = [(IN_DOUBT, 1, 0, 5), (IN_DOUBT, 1, 6, 9), (OWED, 1, 5, 6)];
        let wrong = [
            vec![right[1], right[0], right[2]],
            vec![(IN_DOUBT, 1, 0, 6), right[1]],
            vec![(IN_DOUBT, 1, 5, 5)],
            vec![(IN_DOUBT, 1, TICKS, OPEN)],
            vec![(NOT_IN_DOUBT, 1, 0, OPEN)],
            vec![(4, 1, 0, 5)],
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
        for doubts in examples().into_iter().skip(1) {
            let row = match doubts.in_doubt.listed_in() {
                Some(_) => (4, 0, 1),
                None => (5, 39, 41),
            };
            assert!(matches!(beside(doubts, row), Owing::Unknown));
        }
    }
}
