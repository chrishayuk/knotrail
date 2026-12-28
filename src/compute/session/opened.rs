//! Taking over what a repository holds of a session.
use super::Session;
use crate::compute::{
    dirty::Written,
    evidence::Filing,
    log::{
        tables::{Lost, Rows, Span, NOTHING},
        Notes, Verdict,
    },
    timeline::Held,
    Operations,
};
use crate::Pin;

/// No digest of refutations is this one.
const UNKNOWN: Pin = [u8::MAX; 32];

impl<O: Operations> Session<O> {
    /// Take over what a save says of results. What it does not vouch for stays in
    /// doubt, and so does a value that the codec reads as another one than it was.
    /// Returns how many were damaged, and whether all is there that held. Then what
    /// has no row was in doubt. Otherwise [`Session::lose`] has to follow.
    pub(in crate::compute) fn restore(&mut self, rows: Rows<O::Value>) -> (u64, bool) {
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
    /// Everything that is in doubt now had a result when this was saved.
    pub(in crate::compute) fn lose(&mut self) {
        self.state.lose();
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
            recovered,
        });
        if refuted != Some(NOTHING) && recovered.is_none() {
            // It was given nothing that was saved, so it begins to count here.
            self.doubt_checkpoints();
        }
    }
}
