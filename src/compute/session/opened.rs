//! Taking over what a repository holds of a session.
use super::Session;
use crate::compute::{
    dirty::Written,
    evidence::Filing,
    log::{
        tables::{Doubts, Lost, Owing, Rows, Span, NOTHING},
        Notes, Verdict,
    },
    timeline::Held,
    Operations, Place,
};
use crate::{
    compute::stale::Stale,
    ordered2::{Graph, Maps, Store},
    Error, Id, Pin,
};
use std::{collections::BTreeSet, sync::OnceLock};

/// No digest of refutations is this one.
const UNKNOWN: Pin = [u8::MAX; 32];

/// Marks that can be compared with others whose occurrences are listed in this commit. None
/// if these do not fit their own.
fn spelled(store: &Store<'_>, listed: Option<Pin>, places: Stale) -> Option<Stale> {
    let Some((commit, count, _)) = places
        .whole()
        .filter(|(commit, ..)| Some(*commit) != listed)
    else {
        return Some(places);
    };
    let mut whole = vec![];
    let graph = Graph::named(store, commit).ok()?;
    let visited = graph.visit_nodes(|node| {
        whole.extend(Some(node.id).filter(|id| places.is_everywhere(*id)));
        Ok::<_, Error>(())
    });
    visited.ok()?;
    (whole.len() as u64 == count).then(|| places.spelled_out(whole))
}
/// The occurrences that one of these names and that the commit does not have whose
/// occurrences are in doubt everywhere. The evidence can have gone over to another graph
/// since they were in one. None if the commit cannot be read.
fn outside(store: &Store<'_>, listed: Option<Pin>, named: [&Stale; 3]) -> Option<BTreeSet<Id>> {
    let Some(commit) = listed else {
        return Some(BTreeSet::new());
    };
    let graph = Graph::named(store, commit).ok()?;
    let named: BTreeSet<Id> = named.into_iter().flat_map(Stale::named).collect();
    let mut outside = BTreeSet::new();
    for id in named {
        match graph.node(id) {
            Ok(_) => {}
            Err(Error::Missing) => _ = outside.insert(id),
            Err(_) => return None,
        }
    }
    Some(outside)
}

impl<O: Operations> Session<O> {
    /// Take over what a save says of results. What it does not vouch for stays in
    /// doubt, and so does a value that the codec reads as another one than it was.
    /// Returns how many were damaged, and whether all is there that held. Then what
    /// has no row was in doubt. Otherwise [`Session::lose_but`] has to follow, as after
    /// graphs were derived again.
    pub(in crate::compute) fn restore(
        &mut self,
        rows: Rows<O::Value>,
        is_derived: bool,
    ) -> (u64, bool) {
        let Rows {
            mut spans,
            left_out,
            written: last,
        } = rows;
        let is_true = |held: &Held<O::Value>| match held {
            Held::Value { identity, value } => self.ops.identity(value) == *identity,
            Held::Pending(_) => true,
        };
        let mut damaged = 0;
        for span in spans.iter_mut().flat_map(|(_, spans)| spans) {
            if span.held.as_ref().is_ok_and(|p| !is_true(&p.kept.held)) {
                span.held = Err(Lost::Damaged);
            }
            damaged += u64::from(matches!(span.held, Err(Lost::Damaged)));
        }
        let state = &mut self.state;
        let ticks = state.evidence.ticks();
        let changes = state.dirty.changes();
        let mut is_whole = last.is_some_and(|last| last.gaps == 0);
        let (spans, left_out) = match last {
            Some(last) => {
                state.dirty.saved(Written { changes, ..last });
                (spans, left_out)
            }
            // Every result is in doubt, and found by its cause or computed.
            None => {
                state.dirty.everything();
                (vec![], vec![])
            }
        };
        // What was computed to get here may have no row that says so. The next save
        // writes one.
        for node in state.results.nodes() {
            state.dirty.note(node, 0, u64::MAX, ticks);
        }
        // A damaged row can be in the place of another one, or belong nowhere, and
        // what counts the results is wrong if one of them is gone. The next save
        // writes and counts all of it.
        let mut held = spans.iter().flat_map(|(_, spans)| spans).map(|s| &s.held);
        if held.any(Result::is_err) {
            state.dirty.everything();
        }
        if is_derived && is_whole {
            let mut rows = Stale::default();
            let ranges = spans.iter().flat_map(|(node, spans)| {
                let ranges = spans.iter().filter(|span| span.held.is_ok());
                ranges.map(|span| (*node, span.first, span.until))
            });
            for (node, first, until) in ranges.chain(left_out.iter().copied()) {
                rows.insert(node, first, until, ticks);
            }
            state.rows = Some(rows);
        }
        for (node, first, until) in left_out {
            // Something was computed to get here, so it says already what holds.
            match state.results.has_runs(node) {
                true => {
                    is_whole = false;
                    state.dirty.note(node, first, until, ticks);
                }
                false => state.leave_out(node, first, until),
            }
        }
        for (node, spans) in spans {
            // Something was computed to get here, so it says already what holds.
            let is_known = state.results.has_runs(node);
            let mut whole = vec![];
            for Span { first, until, held } in spans {
                match held {
                    Ok(placed) if !is_known && first < ticks => {
                        state.settle_between(node, first, until);
                        whole.push((first, until, placed));
                    }
                    _ => {
                        is_whole = false;
                        state.dirty.note(node, first, until, ticks);
                    }
                }
            }
            state.results.restore(node, whole);
        }
        (damaged, is_whole)
    }
    /// What this holds from now on can come from the shared results of this
    /// [epoch](crate::compute::memo::Lent::taken).
    pub(in crate::compute) fn take_from(&mut self, epoch: i64) {
        self.state.taken = OnceLock::from(epoch);
    }
    /// These results came from a checkpoint. [`Self::lose_but`] says which of them are due.
    pub(in crate::compute) fn took(&mut self, entry: u64, places: Vec<Place>) {
        self.state.due.push((entry, places));
    }
    /// Everything that is in doubt now had a result when this was saved, but for what the
    /// file lists. If it does not know, all of it is lost and owed, but for what a row
    /// speaks for that was left out here: there was a result, or a limit at opening would
    /// change what a call is charged. It must not be in doubt then: something above it can
    /// hold, and that would not hear of a change.
    ///
    /// **This comes at the end of every opening that is not whole. What the opening itself
    /// established, from a checkpoint or by learning graphs again, stays due where the file
    /// says that it was in doubt.** The value is kept, so nothing has to run for it, and
    /// whoever needs it pays.
    pub(in crate::compute) fn lose_but(&mut self, store: &Store<'_>, owing: Owing) {
        let listed = self.state.stale.listed_in();
        let rows = self.state.rows.take();
        let has_rows = matches!(owing, Owing::NoGap);
        let doubts = match owing {
            Owing::Never => return self.state.lose(),
            Owing::Unknown => None,
            // Whatever has no row was in doubt.
            Owing::NoGap => rows.map(|rows| (rows, Stale::default())),
            Owing::Listed(doubts) => {
                let Doubts { in_doubt, owed } = *doubts;
                let both = [in_doubt, owed].map(|places| spelled(store, listed, places));
                let [in_doubt, owed] = both;
                in_doubt.zip(owed)
            }
        };
        let known = doubts.and_then(|(mut first, mut owed)| {
            for id in outside(store, listed, [&first, &owed, &self.state.stale])? {
                first.announce(id);
                owed.announce(id);
                self.state.announce(id);
            }
            let due = |node, (start, end)| match has_rows {
                true => first.gaps(node, start, end),
                false => [&first, &owed]
                    .map(|marks| marks.parts(node, start, end))
                    .concat(),
            };
            self.state.owe_again(due);
            let in_doubt = match has_rows {
                true => self.state.stale.without(&first),
                false => first,
            };
            let places = self.state.stale.without(&in_doubt);
            let free = places.without(&owed);
            let owed = places.without(&free);
            Some((places, owed))
        });
        let all = || {
            // If only now a graph cannot be read, rows were left out as with a list: holes
            // between them are joined, and nobody looked at their results. All of that is
            // free then, and would not be without a limit. No answer depends on it.
            let owed = self.state.stale.without(&self.state.lost);
            (self.state.stale.clone(), owed)
        };
        let (places, owed) = known.unwrap_or_else(all);
        self.state.lose_these(places, owed);
    }
    /// Give up what [`Options::held_evidence`](crate::compute::Options::held_evidence)
    /// leaves no room for, of what a save took for good.
    pub(in crate::compute) fn file(&mut self, filing: Option<Filing<O::Value>>) {
        if let Some(filing) = filing {
            self.state.evidence.file(filing, self.options.held_evidence);
        }
    }
    /// Go on behind the last entry of a log, with results from a repository in which
    /// there are these refutations. If they are not known, every graph that was learned
    /// is in doubt.
    pub(in crate::compute) fn opened(
        &mut self,
        notes: Notes<O::Value>,
        refuted: Option<Pin>,
        recovered: Option<(u64, Pin)>,
    ) {
        self.state.notes = notes;
        // If it is not known, no digest is the right one.
        self.state.sound = Some(UNKNOWN);
        self.judged(&Verdict {
            refuted,
            is_sound: true,
            is_questioned: false,
            had_others: false,
            recovered,
        });
        if refuted != Some(NOTHING) && recovered.is_none() {
            // It was given nothing that was saved, so it begins to count here.
            self.doubt_checkpoints();
        }
    }
}
