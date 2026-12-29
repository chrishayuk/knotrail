//! Which checkpoints of a session count.
use super::{checkpoint::Receipt, Entry, Fact, Note, Unread};
use crate::{compute::evidence::Correction, Pin};
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt,
};

/// Where a checkpoint stands with its session.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Standing {
    /// The entry that names it.
    pub entry: u64,
    /// Its digest.
    pub checkpoint: Pin,
    /// Number of ticks before it.
    pub ticks: u64,
    /// Whether a later entry changed a tick before it. That is final, also if
    /// the change is taken back.
    pub is_void: bool,
    /// Whether somebody verified it and found no difference. This is taken back if
    /// the checkpoint that it was made again from is refuted.
    pub is_confirmed: bool,
    /// Whether somebody verified it and found one.
    pub is_refuted: bool,
    /// Whether a saved result was found to be wrong, here or in another session of the
    /// repository, and this was made before the session had given up what it held then.
    /// The log does not say so. It says nothing against the checkpoint, which costs time.
    pub is_doubted: bool,
    /// The entry of the checkpoint that it was made again from to confirm it, or
    /// zero for the beginning.
    from: u64,
}
impl Standing {
    /// Whether it counts. A session goes on from it if those that it builds on
    /// count too and all of them are there. Two receipts that disagree take that
    /// away for good.
    pub fn has_authority(&self) -> bool {
        self.is_confirmed && !self.is_refuted && !self.is_void && !self.is_doubted
    }
}
/// Why a receipt is not taken into the log.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Unadmitted {
    /// This session has no such checkpoint, or it is in a probe.
    Unknown,
    /// A tick before the checkpoint changed since. It stays void also after the
    /// change was taken back.
    Void,
    /// The checkpoint that it was made again from does not count, or not any
    /// more. So the receipt says nothing, whatever it found.
    Unfounded,
}
impl fmt::Display for Unadmitted {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Unknown => "the session has no such checkpoint",
            Self::Void => "a tick before the checkpoint has changed since",
            Self::Unfounded => "the checkpoint it was made again from does not count",
        })
    }
}
impl std::error::Error for Unadmitted {}
/// Which checkpoints that count serve somebody who goes on from a log.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[must_use = "a session can count on checkpoints that are lost"]
#[non_exhaustive]
pub struct Serving {
    /// The entry of the latest one that a session can go on from, or None if it
    /// has to begin with the first entry. The store has to have its commits.
    pub goes_on_from: Option<u64>,
    /// The entries of those that count and whose content is not with the log. It is
    /// missing, damaged or does not belong there.
    pub lost: Vec<u64>,
    /// The entries of those that count and are there, but build on one that is lost
    /// or does not count, or that was made under other methods. Nobody can go on from
    /// them.
    pub stranded: Vec<u64>,
    /// The entries of those that count and are there, and were made under other
    /// methods than those that were asked about.
    pub other_methods: Vec<u64>,
    /// Whether nobody can tell any more which results that have no row there were. Then a
    /// session that is opened from here can be charged for restoring one, or can restore
    /// one for nothing if only v0.9.0 ever saved it. Its answers are the same. Only
    /// [`tables::audit`](super::tables::audit) looks.
    pub charges_unknown: bool,
}
/// Every checkpoint of a session.
#[derive(Clone, Debug, Default)]
pub(in crate::compute) struct Standings {
    /// The oldest first.
    pub all: Vec<Standing>,
    /// The entry of the checkpoint that each one builds on, for those whose
    /// content is known to have been there: made by this session, or with the log
    /// that it was made from. Only those under the methods that are asked about.
    pub held: BTreeMap<u64, Option<u64>>,
    /// Those that are there and were made under other methods.
    pub others: BTreeSet<u64>,
}
impl Standings {
    pub fn add(&mut self, entry: u64, checkpoint: Pin, ticks: u64) {
        self.all.push(Standing {
            entry,
            checkpoint,
            ticks,
            is_void: false,
            is_confirmed: false,
            is_refuted: false,
            is_doubted: false,
            from: 0,
        });
    }
    fn at(&self, entry: u64) -> Option<&Standing> {
        let at = self.all.binary_search_by_key(&entry, |s| s.entry);
        Some(&self.all[at.ok()?])
    }
    /// Whether the results of a checkpoint may be taken: it counts, and it was there. What
    /// it builds on need not be, since that has only the commits before its own.
    #[cfg(feature = "sqlite")]
    #[allow(dead_code)]
    pub fn vouches_for(&self, entry: u64) -> bool {
        self.ticks_of(entry).is_some()
    }
    /// The number of ticks before one of these.
    #[cfg(feature = "sqlite")]
    pub fn ticks_of(&self, entry: u64) -> Option<u64> {
        let counts = self.at(entry).filter(|standing| standing.has_authority());
        let there = counts.filter(|_| self.held.contains_key(&entry));
        there.map(|standing| standing.ticks)
    }
    /// A checkpoint and all that it builds on, the latest first. None unless each
    /// of them counts and is there.
    pub fn chain(&self, entry: u64) -> Option<Vec<u64>> {
        let (mut chain, mut next) = (vec![], Some(entry));
        while let Some(entry) = next {
            self.at(entry).filter(|standing| standing.has_authority())?;
            next = *self.held.get(&entry)?;
            chain.push(entry);
        }
        Some(chain)
    }
    /// The latest one that the next can build on. One that nobody verified yet, or
    /// that is lost, would make the next one useless too.
    pub fn last(&self) -> Option<&Standing> {
        let mut all = self.all.iter().rev();
        all.find(|standing| self.chain(standing.entry).is_some())
    }
    pub fn serving(&self) -> Serving {
        let counts = self.all.iter().filter(|s| s.has_authority());
        let useless = counts.map(|s| s.entry).filter(|e| self.chain(*e).is_none());
        let (stranded, gone): (Vec<_>, Vec<_>) =
            useless.partition(|entry| self.held.contains_key(entry));
        let is_other = |entry: &u64| self.others.contains(entry);
        let (other_methods, lost) = gone.into_iter().partition(is_other);
        Serving {
            goes_on_from: self.last().map(|standing| standing.entry),
            lost,
            stranded,
            other_methods,
            charges_unknown: false,
        }
    }
    /// None counts that an entry up to this one names.
    pub fn doubt_through(&mut self, last: u64) {
        let before = self
            .all
            .iter_mut()
            .filter(|standing| standing.entry <= last);
        before.for_each(|standing| standing.is_doubted = true);
    }
    /// A tick changed.
    pub fn changed(&mut self, tick: u64) {
        let after = self.all.iter_mut().filter(|standing| tick < standing.ticks);
        after.for_each(|standing| standing.is_void = true);
    }
    pub fn find(&self, receipt: &Receipt) -> Result<&Standing, Unadmitted> {
        let is_it = |s: &&Standing| (s.entry, s.checkpoint) == (receipt.entry, receipt.checkpoint);
        let standing = self.all.iter().find(is_it).ok_or(Unadmitted::Unknown)?;
        match standing.is_void {
            true => Err(Unadmitted::Void),
            false => Ok(standing),
        }
    }
    /// Returns whether this changes anything.
    pub fn admit(&mut self, receipt: &Receipt) -> Result<bool, Unadmitted> {
        let before = *self.find(receipt)?;
        let counts = |s: &Standing| s.entry == receipt.from && s.has_authority();
        let is_founded =
            receipt.from < receipt.entry && (receipt.from == 0 || self.all.iter().any(counts));
        if !is_founded {
            return Err(Unadmitted::Unfounded);
        }
        let at = self.all.iter().position(|s| s.entry == receipt.entry);
        let now = &mut self.all[at.ok_or(Unadmitted::Unknown)?];
        match receipt.finding {
            None if !before.is_confirmed || receipt.from < before.from => {
                (now.is_confirmed, now.from) = (true, receipt.from);
            }
            None => {}
            Some(_) => {
                now.is_refuted = true;
                self.doubt(receipt.entry);
            }
        }
        Ok(before != self.all[at.unwrap_or_default()])
    }
    /// What was confirmed from this one, and from that again, is not any more.
    fn doubt(&mut self, entry: u64) {
        let mut from = vec![entry];
        while let Some(entry) = from.pop() {
            for later in &mut self.all {
                if later.is_confirmed && later.from == entry {
                    later.is_confirmed = false;
                    from.push(later.entry);
                }
            }
        }
    }
    /// What a call of a running session does to them.
    pub fn note<V>(&mut self, entry: u64, note: &Note<V>) {
        match note {
            Note::Observe { .. } | Note::Verified(_) => {}
            Note::Correct((tick, _), Correction::Replace(_) | Correction::Withdraw(_)) => {
                self.changed(*tick);
            }
            Note::Revise { from, .. } => self.changed(*from),
            Note::Rebase { .. } => self.changed(0),
            Note::Checkpoint {
                checkpoint,
                ticks,
                builds_on,
            } => {
                self.add(entry, **checkpoint, *ticks);
                self.held.insert(entry, *builds_on);
            }
        }
    }
    /// The same from a log. A receipt that a session would not have admitted is
    /// damage.
    pub fn of(entries: &[Entry]) -> Result<Self, Unread> {
        let mut all = Self::default();
        for entry in entries {
            match entry.fact()? {
                Fact::Replace { tick, .. }
                | Fact::Withdraw { tick, .. }
                | Fact::Reinstate { tick, .. }
                | Fact::ObserveLate { tick, .. } => all.changed(tick),
                Fact::Revise { from, .. } => all.changed(from),
                Fact::Rebase { .. } => all.changed(0),
                Fact::Checkpoint { checkpoint, ticks } => {
                    all.add(entry.number(), checkpoint, ticks)
                }
                Fact::Verified(receipt) => {
                    let damaged = Unread::Damaged {
                        entry: entry.number(),
                    };
                    all.admit(&receipt).map_err(|_| damaged)?;
                }
                Fact::Begin(_) | Fact::Observe { .. } | Fact::Contract(_) => {}
            }
        }
        Ok(all)
    }
}
