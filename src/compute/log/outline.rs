//! What opening a session keeps of its log.
use super::{
    remake::{supply, Commits, Start, Unsupplied},
    Entry, Fact, Kind, Log, Standings, Subject, Unmade, Unread,
};
use crate::{
    compute::{evidence::Evidence, Codec, ExecutionContract},
    ordered2::Store,
    Error, Pin,
};

/// A log that is read once, one entry after the other.
///
/// What was observed goes to the evidence, and the entry of it is let go. So this takes
/// little for each tick, however much was observed.
pub(in crate::compute) struct Outlining<'c, C: Codec> {
    codec: &'c C,
    given: &'c ExecutionContract,
    /// Another codec can read the same bytes as other values. So behind an entry that
    /// names another contract nothing is decoded.
    is_foreign: bool,
    /// Whether the log says what each tick ran on.
    is_session: bool,
    /// The entry with which the session recovered, if the repository names one.
    marked: Option<u64>,
    entries: Vec<Entry>,
    followed: Commits,
    observed: u64,
    evidence: Result<Evidence<C::Value>, Unsupplied>,
}
/// What is left of a log. **An entry that observed something is missing,** unless it is the
/// last one, a checkpoint stands on it, or the session recovered with it.
pub(in crate::compute) struct Outline {
    /// Give this to nobody who follows a log or adds to it.
    pub(super) log: Log,
    /// The first tick of each run and the commit it is on, last the one for the tick to
    /// come. Only the first one for an evolution, since the log does not say it.
    pub followed: Commits,
    /// How many ticks were observed.
    pub observed: u64,
}
impl Outline {
    /// The first entry and the last one.
    pub fn ends(&self) -> (&Entry, &Entry) {
        (&self.log.entries[0], self.log.last())
    }
    /// The commit that an evolution starts from.
    pub fn based(&self) -> Pin {
        let entries = self.log.entries.iter().rev();
        let mut bases = entries.filter_map(|entry| match entry.fact() {
            Ok(Fact::Rebase { base }) => Some(base),
            Ok(Fact::Begin(_)) => Some(entry.commit()),
            _ => None,
        });
        bases.next().expect("a log has a beginning")
    }
    /// Every commit that an evolution started from.
    pub fn starts(&self) -> Result<Vec<Pin>, Unread> {
        self.log.starts(self.log.entries.len())
    }
    /// See [`Log::agree`].
    pub fn agree<E>(&self, subject: Subject, given: &ExecutionContract) -> Result<(), Unmade<E>> {
        self.log.agree(subject, given)
    }
    /// See [`Log::known`].
    pub fn known(&self, methods: Option<Pin>) -> Result<Standings, Unread> {
        self.log.known(methods)
    }
    /// See [`Log::start`].
    pub fn start<E>(
        &self,
        is_there: impl FnMut(Pin) -> Result<bool, Error>,
        methods: Option<Pin>,
    ) -> Result<Start, Unmade<E>> {
        self.log.start(is_there, methods)
    }
    /// See [`Log::lacking`]. Every rebase is here.
    pub fn lacking<E>(&self, store: &Store<'_>) -> Result<Option<Pin>, Unmade<E>> {
        self.log.lacking(store)
    }
    /// See [`Log::ticks_before`].
    pub fn ticks_before(&self, entry: u64) -> u64 {
        self.log.ticks_before(entry)
    }
    /// The checkpoints whose results hold where a session starts, the oldest first: the
    /// entry of each, its digest and its number of ticks. The results are not here.
    pub fn held(&self, start: &Start) -> Vec<(u64, Pin, u64)> {
        let held = start.held.iter().map(|entry| {
            let checkpoint = &self.log.checkpoints[entry];
            (*entry, checkpoint.digest(), checkpoint.content.ticks)
        });
        held.collect()
    }
}
impl<'c, C: Codec> Outlining<'c, C> {
    /// Put what was supplied behind this evidence, which has nothing yet.
    pub fn new(
        codec: &'c C,
        given: &'c ExecutionContract,
        evidence: Evidence<C::Value>,
        marked: Option<u64>,
    ) -> Self {
        Self {
            codec,
            given,
            is_foreign: false,
            is_session: false,
            marked,
            entries: vec![],
            followed: vec![],
            observed: 0,
            evidence: Ok(evidence),
        }
    }
    /// The next entry, which was found whole.
    pub fn take(&mut self, entry: Entry) {
        match entry.fact() {
            Ok(Fact::Begin(begin)) => {
                self.is_foreign = begin.contract != *self.given;
                self.is_session = begin.subject == Subject::Session;
                self.followed.push((0, entry.commit()));
            }
            Ok(Fact::Contract(contract)) => self.is_foreign |= contract != *self.given,
            Ok(Fact::Observe { .. }) => {
                self.observed += 1;
                self.follow(self.observed, &entry);
            }
            Ok(Fact::Revise { from, .. }) if self.is_session && from <= self.observed => {
                self.followed.retain(|(tick, _)| *tick < from);
                self.follow(from, &entry);
            }
            _ => {}
        }
        if let (false, Ok(evidence)) = (self.is_foreign, &mut self.evidence) {
            let supplied = supply(evidence, &entry, self.codec, |evidence, values| {
                let (_, filed, bytes) = entry.filed(evidence.ticks());
                evidence.push_filed(values, filed, bytes);
            });
            // The first refusal counts, and only if all of the log is whole.
            if let Err(refused) = supplied {
                self.evidence = Err(refused);
            }
        }
        let is_checkpoint = entry.kind() == Kind::Checkpoint;
        self.entries.pop_if(|last| {
            let is_needed = is_checkpoint || self.marked == Some(last.number());
            last.kind() == Kind::Observe && !is_needed
        });
        self.entries.push(entry);
    }
    fn follow(&mut self, tick: u64, entry: &Entry) {
        if self.is_session && self.followed.last().map(|(_, pin)| *pin) != Some(entry.commit()) {
            self.followed.push((tick, entry.commit()));
        }
    }
    /// What is left, and what was supplied. That is refused only after whatever the log
    /// itself is refused for.
    #[allow(clippy::type_complexity)]
    pub fn finish(self) -> Result<(Outline, Result<Evidence<C::Value>, Unsupplied>), Unread> {
        let outline = Outline {
            log: Log::of_whole(self.entries)?,
            followed: self.followed,
            observed: self.observed,
        };
        Ok((outline, self.evidence))
    }
}
