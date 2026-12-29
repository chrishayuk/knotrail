//! Whether what an evolution learned is in doubt, and a state beside the one that is
//! doubted. See `docs/doubted-learning.md`.
use super::Session;
#[cfg(feature = "sqlite")]
use crate::compute::{
    bases::{BaseTrust, Looked},
    log::{
        tables::{Source, NOTHING},
        Verdict,
    },
};
use crate::{
    compute::{
        log::Note, memo::Lent, state::State, unwind::concluded, Absent, Operations, Place, Refusal,
    },
    ordered2::Graph,
    Pin,
};
#[cfg(feature = "sqlite")]
use std::sync::Arc;
use std::{
    mem,
    sync::atomic::{AtomicBool, Ordering::Relaxed},
};

/// What a session knows of doubt.
#[derive(Debug, Default)]
pub(in crate::compute) struct Doubt {
    /// How often it was told of a refutation. What was learned again before the last one
    /// does not count.
    times: u64,
    /// The entry with which it had learned everything after the last refutation that it
    /// knows of, and its digest. Zero if it began after that.
    #[cfg_attr(not(feature = "sqlite"), allow(dead_code))]
    recovered: Option<(u64, Pin)>,
    /// The last entry when it gave up what it held, or zero. A checkpoint that an earlier
    /// one names does not count.
    #[cfg_attr(not(feature = "sqlite"), allow(dead_code))]
    since: u64,
    /// The refutations when it began, if it was told before its first tick.
    #[cfg_attr(not(feature = "sqlite"), allow(dead_code))]
    begun: Option<Pin>,
    /// Set by a lookup that found out about another refutation. See [`Session::notice`].
    is_heard: AtomicBool,
    /// Whether graphs that it learned may come from a wrong result.
    is_doubtful: bool,
    /// The commit that it followed before everything was learned again, while the save
    /// that completes this is under way.
    completes: Option<Pin>,
    /// Where a corrected evolution comes from. One that was opened leaves that to its row.
    #[cfg(feature = "sqlite")]
    source: Option<Arc<Source>>,
    /// What was found out about the graph that this was given.
    #[cfg(feature = "sqlite")]
    pub(super) base: Looked,
}
#[cfg(feature = "sqlite")]
impl Doubt {
    /// Whether a lookup of this call found out about another refutation.
    pub(super) fn is_told(&self) -> bool {
        self.is_heard.load(Relaxed)
    }
    /// There are other refutations. A warning stays, and nothing else that was said does.
    fn asks_again(&mut self) {
        if self.base.trust == BaseTrust::NoKnownIssue {
            self.base = Looked::default();
        }
    }
}
impl<O: Operations> Session<O> {
    pub(in crate::compute) fn is_doubtful(&self) -> bool {
        self.doubt.is_doubtful
    }
    /// The same, or a lookup of the last call found out and the next call will be refused.
    pub(in crate::compute) fn will_be_doubtful(&self) -> bool {
        self.is_doubtful() || self.is_driven && self.doubt.is_heard.load(Relaxed)
    }
    /// A result was found to be wrong. Only an evolution learns from results.
    pub(in crate::compute) fn question(&mut self) {
        self.doubt.times += 1;
        self.doubt.is_doubtful |= self.is_driven;
        self.doubt.recovered = None;
        #[cfg(feature = "sqlite")]
        self.doubt.asks_again();
        self.doubt_checkpoints();
    }
    /// No checkpoint so far counts any more in the repository that this is saved in. A log
    /// that is kept elsewhere does not say so, and then all of it is as the log says.
    pub(in crate::compute) fn doubt_checkpoints(&mut self) {
        self.doubt.since = self.state.notes.last();
        if self.state.sound.is_some() {
            self.state.notes.doubt_through(self.doubt.since);
        }
    }
    /// See [`Doubt::since`].
    #[cfg(feature = "sqlite")]
    pub(in crate::compute) fn doubted_through(&self) -> u64 {
        self.doubt.since
    }
    /// What the repository says of refutations while this is opened. Lookups compare with it.
    #[cfg(feature = "sqlite")]
    pub(in crate::compute) fn knows(&mut self, refuted: Option<Pin>) {
        self.state.sound = refuted;
    }
    /// Where this may look results up, and what it knows of refutations.
    pub(in crate::compute) fn lent(&self) -> Option<Lent<'_, O::Value>> {
        let from = self.saved.as_deref().filter(|_| self.state.is_lent)?;
        Some(Lent {
            from,
            known: self.state.sound,
            is_refuted: &self.doubt.is_heard,
            taken: &self.state.taken,
        })
    }
    /// At the beginning of a call: if a lookup of the last one found out that a result was
    /// refuted, everything here is given up, and nothing is looked up before the next save.
    pub(in crate::compute) fn notice(&mut self) {
        if !self.state.is_probe() && mem::take(self.doubt.is_heard.get_mut()) {
            self.give_up();
            self.question();
            self.state.is_lent = false;
        }
    }
    /// How often that happened.
    pub(in crate::compute) fn questioned(&self) -> u64 {
        self.doubt.times
    }
    /// Take over what a save found out, or whoever opened this.
    #[cfg(feature = "sqlite")]
    pub(in crate::compute) fn judged(&mut self, verdict: &Verdict) {
        if verdict.is_questioned || verdict.refuted.is_none() {
            self.question();
        }
        if verdict.refuted.is_some() {
            self.state.sound = verdict.refuted;
        }
        self.doubt.recovered = verdict.recovered;
        let has_none = verdict.refuted == Some(NOTHING);
        if has_none {
            self.doubt.base = Looked::nothing_refuted();
        } else if self.doubt.base.refuted != verdict.refuted {
            self.doubt.asks_again();
        }
        if !has_none {
            // The same as whoever opens this finds. If nothing says since when it holds
            // nothing from before, no checkpoint counts.
            let last = self.state.notes.last();
            let since = verdict.recovered.map_or(last, |(entry, _)| entry);
            self.doubt.since = self.doubt.since.max(since);
            self.state.notes.doubt_through(self.doubt.since);
        }
        self.doubt.is_doubtful |= self.is_driven && !has_none && verdict.recovered.is_none();
    }
    /// A save that would have ended the doubt found other refutations, by now these. The
    /// next one compares with them, or it would be refused for ever.
    #[cfg(feature = "sqlite")]
    pub(in crate::compute) fn questioned_by(&mut self, refuted: Option<Pin>) {
        self.give_up();
        self.judged(&Verdict {
            refuted,
            is_sound: false,
            is_questioned: true,
            had_others: false,
            recovered: None,
        });
    }
    #[cfg(feature = "sqlite")]
    pub(in crate::compute) fn recovered(&self) -> Option<(u64, Pin)> {
        self.doubt.recovered
    }
    /// The refutations when it began. See [`Sessions::begin`](crate::compute::Sessions::begin).
    #[cfg(feature = "sqlite")]
    pub(in crate::compute) fn begun(&self) -> Option<Pin> {
        self.doubt.begun
    }
    #[cfg(feature = "sqlite")]
    pub(in crate::compute) fn begins(&mut self, refuted: Pin) {
        self.doubt.begun = Some(refuted);
    }
    /// See [`Sessions::begin_corrected`](crate::compute::Sessions::begin_corrected).
    #[cfg(feature = "sqlite")]
    pub(in crate::compute) fn source(&self) -> Option<&Arc<Source>> {
        self.doubt.source.as_ref()
    }
    #[cfg(feature = "sqlite")]
    pub(in crate::compute) fn comes_from(&mut self, source: Source) {
        self.doubt.source = Some(Arc::new(source));
    }
    /// A log that is followed learns everything anew here.
    pub(in crate::compute) fn learned_anew(&mut self) {
        self.doubt.is_doubtful &= !self.is_remaking;
    }
    /// Every graph was learned again.
    pub(in crate::compute) fn trust_again(&mut self) {
        self.doubt.is_doubtful = false;
    }
    /// Refuse a change while graphs are in doubt. Whoever follows a log does what it says.
    pub(in crate::compute) fn is_changeable(&mut self) -> Result<(), Refusal<O::Error>> {
        self.notice();
        match self.doubt.is_doubtful && !self.is_remaking {
            true => Err(Refusal::Doubtful),
            false => Ok(()),
        }
    }
    pub(in crate::compute) fn completes(&mut self, old: Option<Pin>) {
        self.doubt.completes = old;
    }
    /// The commit that is replaced, if the save under way completes learning again.
    #[cfg(feature = "sqlite")]
    pub(in crate::compute) fn completing(&self) -> Option<Pin> {
        self.doubt.completes
    }
    pub(in crate::compute) fn state_mut(&mut self) -> &mut State<O::Value> {
        &mut self.state
    }
    /// The commit that the first tick runs on.
    pub(in crate::compute) fn based_on(&self) -> Pin {
        let first = self.state.revisions.at(0);
        first.unwrap_or_else(|| self.revision())
    }
    pub(in crate::compute) fn can_correct(
        &self,
        (tick, node): Place,
        is_judged: bool,
    ) -> Result<(), Refusal<O::Error>> {
        if tick >= self.ticks() {
            return Err(Absent::Tick(tick).into());
        }
        if is_judged && self.state.evidence.recorded((tick, node))?.is_none() {
            return Err(Absent::Observation { node, tick }.into());
        }
        Ok(())
    }
    /// A state in which every tick runs on this graph and nothing is known. Evidence and
    /// notes stay here.
    pub(in crate::compute) fn anew(
        &mut self,
        graph: &Graph<'_>,
    ) -> Result<State<O::Value>, Refusal<O::Error>> {
        let ticks = self.ticks();
        let mut new = State::new(graph.commit(), self.options.budget.logical);
        // Nothing that was remembered may stand in for what has to run again.
        self.memo.clear();
        mem::swap(&mut self.state, &mut new);
        // This asks the consumer, who can panic. The old state comes back in any case.
        let ask = |session: &mut Self| session.declare_all(graph, ticks);
        concluded(self, ask, |session, _| {
            mem::swap(&mut session.state, &mut new);
        })?;
        Ok(new)
    }
    fn declare_all(&mut self, graph: &Graph<'_>, ticks: u64) -> Result<(), Refusal<O::Error>> {
        if self.open_index(graph).is_err() {
            self.declare(graph)?;
        }
        if ticks > 0 {
            let (count, _) = graph.counts()?;
            self.state.doubt_everything(graph.commit(), count);
        }
        self.state.revisions = crate::compute::revisions::Revisions::fixed(graph.commit(), ticks);
        self.state.is_lent = false;
        self.state.dirty.everything();
        Ok(())
    }
    /// Go over to another state, with the evidence and the notes of this one.
    pub(in crate::compute) fn exchange(&mut self, other: &mut State<O::Value>) {
        mem::swap(&mut self.state, other);
        mem::swap(&mut self.state.evidence, &mut other.evidence);
        mem::swap(&mut self.state.notes, &mut other.notes);
        self.state.sound = other.sound;
        self.affected.clear();
        self.rows.begin(self.revision());
    }
    /// Note something that no call says.
    pub(in crate::compute) fn note(&mut self, note: Note<O::Value>, commit: Pin) {
        let limit = self.options.budget.logical;
        self.state.notes.add(note, commit, limit);
    }
}
