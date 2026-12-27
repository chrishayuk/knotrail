//! What a running session was told and no save has taken yet.
use super::{Entry, Fact};
use crate::{
    compute::{
        evidence::{Correction, Evidence},
        Codec, Place, Work,
    },
    Error, Pin,
};
use std::{collections::BTreeSet, sync::Arc};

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
}
/// A note, the commit for the next tick after that call and the logical work that
/// it was allowed, if that was bounded.
pub(in crate::compute) struct Noted<V> {
    note: Note<V>,
    commit: Pin,
    limit: Option<Box<Work>>,
}
impl<V> Noted<V> {
    pub(super) fn sealed<C>(&self, before: &Entry, codec: &C, evidence: &Evidence<V>) -> Entry
    where
        C: Codec<Value = V>,
    {
        let fact = match &self.note {
            Note::Observe { tick } => Fact::Observe {
                tick: *tick,
                values: evidence.observations[*tick as usize]
                    .iter()
                    .map(|(id, value)| (*id, codec.encode(value)))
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
        };
        Entry::seal(
            Some(before),
            self.commit,
            self.limit.as_deref().copied(),
            &fact,
        )
    }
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
    ticks: u64,
    /// The number of the save among those that wrote results, and how much had
    /// changed in the session by then. None if it was not saved into tables.
    #[cfg_attr(not(feature = "sqlite"), allow(dead_code))]
    pub(super) derived: Option<(i64, u64)>,
}
impl Saved {
    #[cfg(feature = "sqlite")]
    pub(in crate::compute) fn at_turn(&mut self, turn: i64, changes: u64) {
        self.derived = Some((turn, changes));
    }
    #[cfg(feature = "sqlite")]
    pub(in crate::compute) fn turn(&self) -> Option<(i64, u64)> {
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
#[derive(Default)]
pub(in crate::compute) struct Moved {
    pub is_all: bool,
    pub ticks: BTreeSet<u64>,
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
}
impl<V> Notes<V> {
    pub fn new(base: Pin, limit: Work) -> Self {
        Self {
            session: Arc::default(),
            base: (base, bounded(limit)),
            unsaved: vec![],
            saved: None,
            moved: Moved::default(),
        }
    }
    pub fn base(&self) -> (Pin, Option<Work>) {
        self.base
    }
    pub fn unsaved(&self) -> &[Noted<V>] {
        &self.unsaved
    }
    pub fn add(&mut self, note: Note<V>, commit: Pin, limit: Work) {
        self.unsaved.push(Noted {
            note,
            commit,
            limit: bounded(limit).map(Box::new),
        });
    }
    /// A tick runs on another commit now. Only one that was saved matters.
    pub fn moved(&mut self, tick: u64) {
        if self.saved.as_ref().is_some_and(|saved| tick < saved.ticks) {
            self.moved.ticks.insert(tick);
        }
    }
    pub fn moved_all(&mut self) {
        self.moved.is_all = self.saved.is_some();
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
        let is_complete = self.unsaved.is_empty();
        self.saved = Some(saved);
        self.moved = Moved {
            // The session went on before this, so what moved then is not known.
            is_all: !is_complete,
            ticks: BTreeSet::new(),
        };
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
    pub fn opened(first: &Entry, last: &Entry, ticks: u64, is_right: bool) -> Self {
        let base = (first.commit(), first.limit());
        let mut notes = Self::new(base.0, Work::UNLIMITED);
        let saved = notes.saved((first.digest(), last), ticks);
        notes.made(saved, base);
        notes.moved.is_all = !is_right;
        notes
    }
    pub fn clear(&mut self) {
        self.unsaved.clear();
    }
    /// The session was made from a log that ends like this. Whether what is
    /// derived from it is still there is not known, so the next save looks.
    /// It began with this commit and limit, not with those it was made under.
    pub fn made(&mut self, saved: Saved, base: (Pin, Option<Work>)) {
        self.base = base;
        self.unsaved.clear();
        self.saved = Some(saved);
        self.moved = Moved {
            is_all: true,
            ticks: BTreeSet::new(),
        };
    }
}
