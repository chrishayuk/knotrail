//! What a session says of each occurrence at each tick, put into rows and read
//! back.
use super::{
    ledger::{tallies, tick, Ledger, Row, Tally, RESULTS},
    results::{self, Bytes},
    sql, Failed, Known,
};
use crate::{
    compute::{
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

/// Take back what rows say of places that changed since the last save. If it is
/// not known which, every row of the session goes.
pub(super) fn close<O: Operations>(
    ledger: &mut Ledger<'_>,
    known: &Known,
    session: &Session<O>,
) -> Result<(), Failed> {
    let ticks = session.ticks();
    match session.state().dirty.since(ledger.turn(known.id)) {
        None => ledger.clear_all(known.id),
        Some(spans) => spans.into_iter().try_for_each(|(node, start, end)| {
            // Ticks can have been taken back since. The last one speaks for all to come.
            let start = start.min(ticks.saturating_sub(1));
            ledger.clear(known, node, (start, end))
        }),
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
pub(in crate::compute) fn add<O, C>(
    ledger: &mut Ledger<'_>,
    known: &Known,
    codec: &C,
    session: &Session<O>,
    turn: i64,
    capacity: u64,
) -> Result<(), Failed>
where
    O: Operations,
    C: Codec<Value = O::Value>,
{
    let state = session.state();
    let is_traced = |id| state.order.as_ref().is_none_or(|order| order.is_heard(id));
    let (mut numbers, mut misfits) = (BTreeMap::new(), 0);
    let begun = ledger.written.0;
    for (node, first, until, origin) in missing(session, turn) {
        // Never more than all that may be held, or it would have to go again.
        let left = |ledger: &Ledger<'_>| capacity.saturating_sub(ledger.written.0 - begun);
        let number = match numbers.entry(origin.cause) {
            Entry::Occupied(entry) => *entry.get(),
            Entry::Vacant(entry) => {
                let Some(kept) = state.results.find(&origin.cause) else {
                    continue;
                };
                let number = ledger.result(codec, kept, left(ledger))?;
                misfits += usize::from(number.is_none());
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
    }
    ledger.shrink(capacity)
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
/// Every row of a session.
pub(super) fn read<C: Codec>(
    tx: &Transaction<'_>,
    known: &Known,
    codec: &C,
) -> Result<Spans<C::Value>, Failed> {
    let mut find = tx.prepare(sql::PLACED_OF)?;
    // Each result is decoded once, however many rows name it.
    let mut found: BTreeMap<i64, Option<Kept<C::Value>>> = BTreeMap::new();
    let mut rows = find.query([known.id])?;
    let mut all: Spans<C::Value> = vec![];
    while let Some(r) = rows.next()? {
        let (node, row) = (r.get::<_, i64>(6)? as Id, Row::read(r)?);
        let held = match row.origin(&known.begin, node) {
            None if row.cause.is_none() => Err(Lost::Missing),
            None => Err(Lost::Damaged),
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
    Ok(all)
}
/// Compare what is there with the count. This runs nothing and reads all of it.
pub(super) fn audit(tx: &Transaction<'_>, known: &Known, codec: &Pin) -> Result<(), Failed> {
    let written = tallies(tx)?;
    let is_counted = |owner: i64, now: Tally| {
        let written = written.get(&owner).copied().unwrap_or_default();
        let turn = written.turn;
        (Tally { turn, ..now }) == written
    };
    let (mut now, mut named) = (Tally::default(), BTreeSet::new());
    let mut find = tx.prepare(sql::PLACED_OF)?;
    let mut rows = find.query([known.id])?;
    let mut last: Option<(Id, i64)> = None;
    while let Some(r) = rows.next()? {
        let (node, row) = (r.get::<_, i64>(6)? as Id, Row::read(r)?);
        let overlaps = last.is_some_and(|(id, until)| id == node && row.first < until);
        if row.origin(&known.begin, node).is_none() || overlaps {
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
    let mut find = tx.prepare(sql::RESULTS)?;
    let mut rows = find.query([])?;
    while let Some(r) = rows.next()? {
        let (number, cause, bytes): (i64, Pin, _) = (r.get(0)?, r.get(1)?, Bytes::columns(r, 2)?);
        // One of another codec belongs to another session.
        if named.contains(&number) && !bytes.is_whole(codec, &cause) {
            return Err(Failed::Result(cause));
        }
        all.add(&bytes.digest, bytes.size());
    }
    match is_counted(RESULTS, all) {
        true => Ok(()),
        false => Err(Failed::Derived),
    }
}
