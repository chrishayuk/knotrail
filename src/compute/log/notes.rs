//! What a running session was told and no save has taken yet.
use super::{checkpoint::Receipt, standing::Standings, Entry, Fact};
use crate::{
    compute::{
        dirty::Written,
        evidence::{Correction, Evidence},
        Codec, Place, Work,
    },
    Error, Pin,
};
use std::{collections::BTreeMap, sync::Arc};

/// What one call told. Values are shared with the evidence.
pub(in crate::compute) enum Note<V> {
    /// The evidence keeps what was observed at a tick for good.
    Observe {
        tick: u64,
    },
    Correct(Place, Correction<V>),
    Revise {
        from: u64,
        reason: Option<Box<Pin>>,
    },
    Rebase {
        base: Box<Pin>,
    },
    Checkpoint {
        checkpoint: Box<Pin>,
        ticks: u64,
        /// The entry of the one that it builds on. The checkpoint itself says so.
        builds_on: Option<u64>,
    },
    Verified(Box<Receipt>),
}
/// A note, the commit for the next tick after that call and the logical work that
/// it was allowed, if that was bounded.
pub(in crate::compute) struct Noted<V> {
    note: Note<V>,
    commit: Pin,
    limit: Option<Box<Work>>,
}
impl<V> Noted<V> {
    /// The tick that it observed, if it did.
    #[cfg(feature = "sqlite")]
    pub(super) fn observed(&self) -> Option<u64> {
        match self.note {
            Note::Observe { tick } => Some(tick),
            _ => None,
        }
    }
    pub(super) fn sealed<C>(&self, before: &Entry, codec: &C, evidence: &Evidence<V>) -> Entry
    where
        C: Codec<Value = V>,
    {
        let fact = match &self.note {
            Note::Observe { tick } => Fact::Observe {
                tick: *tick,
                values: evidence
                    .unsaved(*tick)
                    .iter()
                    .map(|(id, value)| (id, codec.encode(value)))
                    .collect(),
            },
            Note::Correct((tick, node), correction) => {
                let (tick, node) = (*tick, *node);
                match correction {
                    Correction::Replace(value) => Fact::Replace {
                        tick,
                        node,
                        value: value.as_ref().map(|value| codec.encode(value)),
                    },
                    Correction::Withdraw(true) => Fact::Withdraw { tick, node },
                    Correction::Withdraw(false) => Fact::Reinstate { tick, node },
                }
            }
            Note::Revise { from, reason } => Fact::Revise {
                from: *from,
                reason: reason.as_deref().copied(),
            },
            Note::Rebase { base } => Fact::Rebase { base: **base },
            Note::Checkpoint {
                checkpoint, ticks, ..
            } => Fact::Checkpoint {
                checkpoint: **checkpoint,
                ticks: *ticks,
            },
            Note::Verified(receipt) => Fact::Verified((**receipt).clone()),
        };
        Entry::seal(
            Some(before),
            self.commit,
            self.limit.as_deref().copied(),
            &fact,
        )
    }
}
/// What a save found out about doubt.
#[derive(Clone, Copy, Debug)]
#[cfg_attr(not(feature = "sqlite"), allow(dead_code))]
pub(in crate::compute) struct Verdict {
    /// A digest of the refutations in the repository by then, if they are known.
    pub refuted: Option<Pin>,
    /// Whether the results of the session count nevertheless.
    pub is_sound: bool,
    /// Whether another session found a result to be wrong since the last save.
    pub is_questioned: bool,
    /// Whether the session took a result of the file, and the results were dropped since because
    /// nothing established them: their count was lost, or they were others.
    pub had_others: bool,
    /// The entry with which an evolution had learned everything after the last
    /// refutation, and its digest.
    pub recovered: Option<(u64, Pin)>,
}
/// How far a save got. Give it to [`super::super::Session::hand_over`] once the
/// save is certain.
#[derive(Clone, Debug)]
#[must_use = "the session keeps what was saved until this is handed over"]
pub struct Saved {
    /// The session that it belongs to.
    session: Arc<()>,
    /// Digest of the first entry.
    begin: Pin,
    /// Entries before this save, and then.
    before: u64,
    entries: u64,
    last: Pin,
    #[cfg_attr(not(feature = "sqlite"), allow(dead_code))]
    ticks: u64,
    /// None if it was not saved into tables.
    #[cfg_attr(not(feature = "sqlite"), allow(dead_code))]
    pub(super) derived: Option<Written>,
    #[cfg_attr(not(feature = "sqlite"), allow(dead_code))]
    verdict: Option<Verdict>,
}
impl Saved {
    #[cfg(feature = "sqlite")]
    pub(in crate::compute) fn with(&mut self, derived: Written, verdict: Verdict) {
        (self.derived, self.verdict) = (Some(derived), Some(verdict));
    }
    #[cfg(feature = "sqlite")]
    pub(in crate::compute) fn verdict(&self) -> Option<Verdict> {
        self.verdict
    }
    #[cfg(feature = "sqlite")]
    pub(in crate::compute) fn derived(&self) -> Option<Written> {
        self.derived
    }
    /// Number of entries in the log, the beginning included.
    pub fn entries(&self) -> u64 {
        self.entries
    }
    /// Digest of the last one.
    pub fn last(&self) -> Pin {
        self.last
    }
}
/// Ticks that were saved and run on another commit now.
///
/// Each with the number of the last entry that moved it, so that a save which is
/// handed over late takes away only what it wrote.
#[derive(Clone, Default)]
pub(in crate::compute) struct Moved {
    pub all: Option<u64>,
    pub ticks: BTreeMap<u64, u64>,
}
fn bounded(limit: Work) -> Option<Work> {
    Some(limit).filter(|limit| *limit != Work::UNLIMITED)
}
pub(in crate::compute) struct Notes<V> {
    /// Tells this session from others.
    session: Arc<()>,
    /// The commit that the session began with, and the logical work that
    /// beginning was allowed.
    base: (Pin, Option<Work>),
    unsaved: Vec<Noted<V>>,
    saved: Option<Saved>,
    moved: Moved,
    /// The checkpoints so far, also what no save has taken yet of them.
    standings: Standings,
}
/// Where notes stood, to go back there.
pub(in crate::compute) struct Before {
    unsaved: usize,
    moved: Moved,
    standings: Standings,
}
impl<V> Notes<V> {
    pub fn before(&self) -> Before {
        Before {
            unsaved: self.unsaved.len(),
            moved: self.moved.clone(),
            standings: self.standings.clone(),
        }
    }
    /// Forget what was noted since then. No save has taken it.
    pub fn go_back(&mut self, before: Before) {
        self.unsaved.truncate(before.unsaved);
        self.moved = before.moved;
        self.standings = before.standings;
    }
    pub fn new(base: Pin, limit: Work) -> Self {
        Self {
            session: Arc::default(),
            base: (base, bounded(limit)),
            unsaved: vec![],
            saved: None,
            moved: Moved::default(),
            standings: Standings::default(),
        }
    }
    pub fn base(&self) -> (Pin, Option<Work>) {
        self.base
    }
    pub fn unsaved(&self) -> &[Noted<V>] {
        &self.unsaved
    }
    pub fn standings(&self) -> &Standings {
        &self.standings
    }
    /// The number of the last entry, whether or not it was saved.
    pub fn last(&self) -> u64 {
        self.next() - 1
    }
    pub fn doubt_through(&mut self, last: u64) {
        self.standings.doubt_through(last);
    }
    pub fn admit(&mut self, receipt: &Receipt) -> Result<bool, super::Unadmitted> {
        self.standings.admit(receipt)
    }
    pub fn add(&mut self, note: Note<V>, commit: Pin, limit: Work) {
        self.standings.note(self.next(), &note);
        self.unsaved.push(Noted {
            note,
            commit,
            limit: bounded(limit).map(Box::new),
        });
    }
    /// The number of the entry that is noted next.
    fn next(&self) -> u64 {
        let saved = self.saved.as_ref().map_or(1, |saved| saved.entries);
        saved + self.unsaved.len() as u64
    }
    /// A tick runs on another commit now. The entry that does this is noted next.
    pub fn moved(&mut self, tick: u64) {
        // Also one that the last save lacks, since the save after it may be made
        // already and not handed over.
        if self.saved.is_some() {
            self.moved.ticks.insert(tick, self.next());
        }
    }
    pub fn moved_all(&mut self) {
        self.moved.all = self.saved.is_some().then(|| self.next());
    }
    #[cfg(feature = "sqlite")]
    pub fn moves(&self) -> &Moved {
        &self.moved
    }
    /// Digest of the beginning, number of entries and digest of the last one
    /// that were handed over.
    pub fn end(&self) -> Option<(Pin, u64, Pin)> {
        let saved = self.saved.as_ref()?;
        Some((saved.begin, saved.entries, saved.last))
    }
    /// Number of ticks when the last save was handed over.
    #[cfg(feature = "sqlite")]
    pub fn saved_ticks(&self) -> u64 {
        self.saved.as_ref().map_or(0, |saved| saved.ticks)
    }
    /// What to hand over once the log reaches from one digest to an entry.
    pub(super) fn saved(&self, (begin, last): (Pin, &Entry), ticks: u64) -> Saved {
        Saved {
            session: self.session.clone(),
            begin,
            before: self.saved.as_ref().map_or(1, |saved| saved.entries),
            entries: last.number() + 1,
            last: last.digest(),
            ticks,
            derived: None,
            verdict: None,
        }
    }
    pub fn hand_over(&mut self, saved: Saved) -> Result<(), Error> {
        let before = self.saved.as_ref().map_or(1, |saved| saved.entries);
        let is_next = Arc::ptr_eq(&saved.session, &self.session) && saved.before == before;
        // A save with nothing new can be handed over again and again.
        if !is_next {
            return Err(Error::Stale);
        }
        self.unsaved.drain(..(saved.entries - before) as usize);
        let entries = saved.entries;
        self.moved.ticks.retain(|_, entry| *entry >= entries);
        self.moved.all = self.moved.all.filter(|entry| *entry >= entries);
        if self.saved.replace(saved).is_none() && !self.unsaved.is_empty() {
            // The session went on before its first save was handed over, and what
            // moved since is not known.
            self.moved.all = Some(entries);
        }
        Ok(())
    }
    /// Commits that nothing derives again and that no save has taken yet.
    #[cfg(feature = "sqlite")]
    pub fn named(&self) -> Vec<Pin> {
        let begun = self.saved.is_none().then_some(self.base.0);
        let told = self.unsaved.iter().filter_map(|noted| match &noted.note {
            Note::Revise { .. } => Some(noted.commit),
            Note::Rebase { base } => Some(**base),
            _ => None,
        });
        begun.into_iter().chain(told).collect()
    }
    /// Begin where a log did, and go on behind its last entry. Every row of a tick
    /// is known to be right unless this is told otherwise.
    #[cfg(feature = "sqlite")]
    pub fn opened(
        (first, last): (&Entry, &Entry),
        ticks: u64,
        is_right: bool,
        standings: Standings,
    ) -> Self {
        let base = (first.commit(), first.limit());
        let mut notes = Self::new(base.0, Work::UNLIMITED);
        let saved = notes.saved((first.digest(), last), ticks);
        notes.made(saved, base, standings);
        if is_right {
            notes.moved.all = None;
        }
        notes
    }
    pub fn clear(&mut self) {
        self.unsaved.clear();
    }
    /// The session was made from a log that ends like this. Whether what is
    /// derived from it is still there is not known, so the next save looks.
    /// It began with this commit and limit, not with those it was made under.
    pub fn made(&mut self, saved: Saved, base: (Pin, Option<Work>), standings: Standings) {
        self.standings = standings;
        self.base = base;
        self.unsaved.clear();
        self.moved = Moved {
            all: Some(saved.entries - 1),
            ticks: BTreeMap::new(),
        };
        self.saved = Some(saved);
    }
}
