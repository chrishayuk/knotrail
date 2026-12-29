//! What a session says of each occurrence at each tick, put into rows and read
//! back.
use super::{
    go_on,
    ledger::{tallies, tick, Ledger, Row, Tally, RESULTS},
    owed::LISTED,
    results, sql,
    whole::{self, as_derived},
    Failed, Known, Put, Stop,
};
use crate::{
    compute::{
        dirty::Written,
        timeline::{Kept, Origin, Placed},
        Codec, Operations, Session,
    },
    Id, Pin,
};
use rusqlite::Transaction;
use std::{
    cmp::Reverse,
    collections::{btree_map::Entry, BTreeMap, BTreeSet},
};

/// How many results that have no room are tried before giving up on the rest.
const MISFITS: usize = 16;

/// Bring what is derived up to date: first take back what no longer holds, which is all of it
/// if a result was found wrong or nobody vouches for them, and then add something. Returns
/// what the second part does.
pub(in crate::compute) fn derive<O: Operations, T>(
    ledger: &mut Ledger<'_>,
    put: &Put,
    session: &Session<O>,
    add: impl FnOnce(&mut Ledger<'_>) -> Result<T, Failed>,
) -> Result<T, Failed> {
    let forgotten = match put.drops_results {
        true => ledger.forget(),
        false => Ok(()),
    };
    forgotten
        .and_then(|()| close(ledger, &put.known, session))
        .and_then(|()| add(ledger))
        .map_err(|failed| as_derived(ledger.tx(), failed))
}
/// Take back what rows say of places that changed since the last save. If it is
/// not known which, every row of the session goes.
fn close<O: Operations>(
    ledger: &mut Ledger<'_>,
    known: &Known,
    session: &Session<O>,
) -> Result<(), Failed> {
    let ticks = session.ticks();
    match session.state().dirty.since(ledger.turn(known.id)) {
        None => ledger.clear_all(known.id),
        Some(mut spans) => {
            // Ticks can have been taken back since. The last one speaks for all to come.
            let last = ticks.saturating_sub(1);
            spans.iter_mut().for_each(|span| span.1 = span.1.min(last));
            ledger.clear(known, spans, ticks)
        }
    }
}
/// What holds where nothing did before, the latest ticks first.
fn missing<O: Operations>(session: &Session<O>, turn: i64) -> Vec<(Id, u64, u64, Origin)> {
    let state = session.state();
    let Some(last) = session.ticks().checked_sub(1) else {
        return vec![];
    };
    let all = || {
        let nodes = state.results.nodes();
        nodes.map(|node| (node, 0, u64::MAX)).collect()
    };
    let mut out = vec![];
    for (node, start, end) in state.dirty.since(turn).unwrap_or_else(all) {
        for (first, until) in state.stale.gaps(node, start.min(last), end) {
            let spans = state.results.spans(node, first, until).into_iter();
            out.extend(spans.map(|(first, until, origin)| (node, first, until, origin)));
        }
    }
    out.sort_unstable_by_key(|(node, first, until, _)| (Reverse(*until), Reverse(*first), *node));
    out
}
/// Add rows and results for what changed since the save before this one, as far
/// as they fit into this many bytes with everything else that is derived.
///
/// Returns whether a result that holds somewhere got no row.
pub(in crate::compute) fn add<O, C>(
    ledger: &mut Ledger<'_>,
    known: &Known,
    codec: &C,
    session: &Session<O>,
    capacity: u64,
) -> Result<bool, Failed>
where
    O: Operations,
    C: Codec<Value = O::Value>,
{
    let state = session.state();
    let is_traced = |id| state.order.as_ref().is_none_or(|order| order.is_heard(id));
    let (mut numbers, mut misfits) = (BTreeMap::new(), 0);
    let begun = ledger.written.0;
    let mut placed = 0;
    let all = missing(session, ledger.turn(known.id));
    let wanted = all.len();
    for (node, first, until, origin) in all {
        // Never more than all that may be held, or it would have to go again.
        let left = |ledger: &Ledger<'_>| capacity.saturating_sub(ledger.written.0 - begun);
        let number = match numbers.entry(origin.cause) {
            Entry::Occupied(entry) => *entry.get(),
            Entry::Vacant(entry) => {
                let Some(kept) = state.results.find(&origin.cause) else {
                    continue;
                };
                let before = ledger.contradictions();
                let number = ledger.result(codec, kept, left(ledger))?;
                let has_no_room = number.is_none() && ledger.contradictions() == before;
                misfits += usize::from(has_no_room);
                *entry.insert(number)
            }
        };
        if misfits >= MISFITS {
            break;
        }
        // Where the provenance is not kept, there is no row to say it.
        let Some(number) = number.filter(|_| is_traced(node)) else {
            continue;
        };
        if left(ledger) < 2 * 104 {
            break;
        }
        ledger.place(known, node, (first, until), &origin, number)?;
        placed += 1;
    }
    ledger.drop_contradicted()?;
    ledger.shrink(capacity)?;
    Ok(placed < wanted)
}
/// Write down whether the rows of a session are all that held, and
/// begin the next turn. `lacks` says that something new got no row.
///
/// Another number of gaps than after the last save of this session means that a
/// row was dropped since, by whoever needed the room.
pub(in crate::compute) fn vouch<O: Operations>(
    ledger: &mut Ledger<'_>,
    known: &Known,
    session: &Session<O>,
    lacks: bool,
) -> Written {
    let state = session.state();
    let turn = ledger.turn(known.id);
    let last = state.dirty.last(turn);
    let has_gap = state.has_gap(turn);
    let (before, now) = (ledger.gaps_before(known.id), ledger.gaps(known.id));
    let was_short = last.is_some_and(|last| last.is_short || last.gaps != before);
    let is_short = lacks || now != before || was_short;
    let gaps = match is_short || has_gap {
        true => (now + 1) | LISTED,
        false => 0,
    };
    ledger.set_gaps(known.id, gaps);
    Written {
        turn: ledger.next_turn(known.id),
        changes: state.dirty.changes(),
        gaps,
        is_short,
        has_gap,
        is_listed: false,
        is_anew: last.is_none(),
    }
}
/// Why a row says nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::compute) enum Lost {
    /// The row or its result is damaged.
    Damaged,
    /// The result is no longer there.
    Missing,
}
/// What a saved row says: from which tick, up to which, and which result.
pub(in crate::compute) struct Span<V> {
    pub first: u64,
    pub until: u64,
    pub held: Result<Placed<V>, Lost>,
}
/// What the rows of a session say, by occurrence and in the order of ticks.
pub(in crate::compute) type Spans<V> = Vec<(Id, Vec<Span<V>>)>;
/// What the rows of a session say.
pub(in crate::compute) struct Rows<V> {
    pub spans: Spans<V>,
    /// Occurrence, first tick and end of rows that ended before the ticks that are
    /// wanted, in this order. Each row is whole, so something held there. **Whether its
    /// result is whole nobody has looked at.** Two are one here only if one begins where
    /// the other ends, since what lies between two others was in doubt.
    pub left_out: Vec<(Id, u64, u64)>,
    /// What the last save wrote down about all of them. None if these are not all of its
    /// rows and no others, or not in order. **Then none can be relied on:** one that is
    /// whole can be from an earlier time and speak for a tick for which it was closed
    /// since.
    pub written: Option<Written>,
}
impl<V> Rows<V> {
    /// Where each of them speaks, also those that are left out.
    pub fn ranges(&self) -> impl Iterator<Item = (Id, u64, u64)> + '_ {
        let spans = self.spans.iter().flat_map(|(node, spans)| {
            let range = move |span: &Span<V>| (*node, span.first, span.until);
            spans.iter().map(range)
        });
        spans.chain(self.left_out.iter().copied())
    }
}
impl<V> Default for Rows<V> {
    /// Nothing is known.
    fn default() -> Self {
        Self {
            spans: vec![],
            left_out: vec![],
            written: None,
        }
    }
}
/// Every row of a session. Each is checked and counted, and the result is read if it
/// holds at this tick or later.
pub(super) fn read<C: Codec>(
    tx: &Transaction<'_>,
    known: &Known,
    codec: &C,
    from: u64,
    stop: Stop<'_>,
) -> Result<Rows<C::Value>, Failed> {
    let counted = tallies(tx)?.remove(&known.id).flatten();
    let mut are_in_order = true;
    let mut now = Tally::default();
    let mut find = tx.prepare(sql::PLACED_OF)?;
    // Each result is decoded once, however many rows name it.
    let mut found: BTreeMap<i64, Option<Kept<C::Value>>> = BTreeMap::new();
    let mut rows = find.query([known.id])?;
    let mut all: Spans<C::Value> = vec![];
    let mut left_out: Vec<(Id, u64, u64)> = vec![];
    let mut last = None;
    while let Some(r) = rows.next()? {
        go_on(stop)?;
        let (node, row) = (r.get::<_, i64>(6)? as Id, Row::read(r)?);
        are_in_order &= follows(last, node, &row);
        last = Some((node, row.until));
        now.add(&row.digest, row.size());
        let held = match row.origin(&known.begin, node) {
            None if row.cause.is_none() => Err(Lost::Missing),
            None => Err(Lost::Damaged),
            Some(_) if tick(row.until) <= from => {
                let (first, until) = (tick(row.first), tick(row.until));
                match left_out.last_mut() {
                    Some((id, _, end)) if (*id, *end) == (node, first) => *end = until,
                    _ => left_out.push((node, first, until)),
                }
                continue;
            }
            Some(origin) => {
                let kept = match found.entry(row.result) {
                    Entry::Occupied(entry) => entry.into_mut(),
                    Entry::Vacant(entry) => entry.insert(results::numbered(tx, codec, row.result)?),
                };
                let placed = kept.clone().map(|kept| Placed {
                    kept,
                    provenance: origin.provenance,
                });
                placed.ok_or(Lost::Damaged)
            }
        };
        let span = Span {
            first: tick(row.first),
            until: tick(row.until),
            held,
        };
        match all.last_mut() {
            Some((id, spans)) if *id == node => spans.push(span),
            _ => all.push((node, vec![span])),
        }
    }
    let counted = counted.filter(|counted| {
        let Tally { turn, gaps, .. } = *counted;
        are_in_order && Tally { turn, gaps, ..now } == *counted
    });
    let written = counted.map(|Tally { turn, gaps, .. }| Written {
        turn,
        gaps,
        ..Written::default()
    });
    Ok(Rows {
        spans: all,
        left_out,
        written,
    })
}
/// Whether a row comes after the one before it, of which this is the occurrence and the
/// end, and begins no earlier than that.
fn follows(last: Option<(Id, i64)>, node: Id, row: &Row) -> bool {
    last.is_none_or(|(id, until)| (id as i64) < node as i64 || id == node && until <= row.first)
}
/// Compare what is there with the count. This runs nothing and reads all of it.
pub(super) fn audit(tx: &Transaction<'_>, known: &Known, codec: &Pin) -> Result<(), Failed> {
    let is_right = compare(tx, known, codec)?;
    let found = whole::check(tx)?;
    if let Some(said) = found.map {
        return Err(Failed::File(said));
    }
    match is_right && found.derived.is_none() {
        true => Ok(()),
        false => Err(Failed::Derived),
    }
}
/// The same without the check of the whole file. Says whether the results are those that
/// were counted.
pub(super) fn compare(tx: &Transaction<'_>, known: &Known, codec: &Pin) -> Result<bool, Failed> {
    let written = tallies(tx)?;
    let is_counted = |owner: i64, now: Tally| {
        let written = written.get(&owner).copied().flatten();
        written.is_some_and(|written| {
            let Tally { turn, gaps, .. } = written;
            (Tally { turn, gaps, ..now }) == written
        })
    };
    let (mut now, mut named) = (Tally::default(), BTreeSet::new());
    let mut find = tx.prepare(sql::PLACED_OF)?;
    let mut rows = find.query([known.id])?;
    let mut last = None;
    while let Some(r) = rows.next()? {
        let (node, row) = (r.get::<_, i64>(6)? as Id, Row::read(r)?);
        if row.origin(&known.begin, node).is_none() || !follows(last, node, &row) {
            let first = tick(row.first);
            return Err(Failed::Placed { node, first });
        }
        last = Some((node, row.until));
        named.insert(row.result);
        now.add(&row.digest, row.size());
    }
    if !is_counted(known.id, now) {
        return Err(Failed::Derived);
    }
    let mut all = Tally::default();
    results::each(tx, |number, cause, of, bytes| {
        // One that only another session names can be of another codec.
        let is_whole = || of == results::number_of(codec) && bytes.is_whole(codec, &cause);
        if named.contains(&number) && !is_whole() {
            return Err(Failed::Result(cause));
        }
        all.add(&bytes.digest, bytes.size());
        Ok(())
    })?;
    let misheld: i64 = tx.query_row(sql::MISHELD, [], |r| r.get(0))?;
    Ok(is_counted(RESULTS, all) && misheld == 0)
}
