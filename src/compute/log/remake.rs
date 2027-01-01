//! A session or an evolution from its log.
use super::{
    borrowed::Borrowed, checkpoint::commit_at, Checkpoint, Content, Entry, Fact, Finding, Kind,
    Log, Receipt, Standing, Standings, Subject, Unread,
};
use crate::{
    compute::{
        evidence::{Correction, Evidence, Tick},
        operation, Budget, Codec, Evaluation, Evolution, Evolve, ExecutionContract, Operations,
        Options, Refusal, Session,
    },
    ordered2::{Graph, Store},
    Error, Hex, Id, Pin,
};
use std::{
    error, fmt,
    sync::{
        atomic::{AtomicBool, Ordering::Relaxed},
        Arc,
    },
};

/// Why a log did not become a session again.
#[derive(Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Unmade<E> {
    /// The log itself cannot be read or followed.
    Unread(Unread),
    /// Another contract held at this entry than that of the operations and the
    /// codec given.
    Contract {
        /// The number of the entry that names it.
        entry: u64,
        /// The one in the log.
        logged: Box<ExecutionContract>,
        /// The one that the caller has.
        given: Box<ExecutionContract>,
    },
    /// The log is that of a session and an evolution was asked for, or the other way
    /// round.
    Subject {
        /// What it is the log of.
        logged: Subject,
    },
    /// A checkpoint was made under other [methods](Operations::methods) than those
    /// given, so computing it again under these says nothing about it.
    OtherMethods {
        /// The number of the entry that names the checkpoint.
        entry: u64,
    },
    /// Only an evolution has entries of this kind, or only a session.
    OtherKind {
        /// The number of the entry.
        entry: u64,
        /// The kind.
        kind: Kind,
    },
    /// The codec does not understand a value.
    Value {
        /// The number of the entry that holds it.
        entry: u64,
    },
    /// The call led to another commit than it did then. The operations are not
    /// deterministic, or changed without a new version.
    OtherCommit {
        /// The number of the entry.
        entry: u64,
        /// The first tick that runs on another commit than it did, or the one that
        /// would come next.
        tick: u64,
        /// The commit that it ran on then.
        logged: Pin,
        /// The one that came out now.
        made: Pin,
    },
    /// A call is refused that was accepted then, for example because the budget
    /// is used up or a commit is not in the store.
    Refused {
        /// The number of the entry.
        entry: u64,
        /// Why.
        refusal: Refusal<E>,
    },
}
impl<E: fmt::Display> fmt::Display for Unmade<E> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unread(unread) => unread.fmt(f),
            Self::Contract {
                entry,
                logged,
                given,
            } => {
                write!(f, "entry {entry} of the log names another contract:")?;
                logged
                    .parts_unlike(given)
                    .try_for_each(|part| write!(f, " {part}"))
            }
            Self::Subject { logged } => {
                let logged = match logged {
                    Subject::Session => "a session",
                    Subject::Evolution => "an evolution",
                };
                write!(f, "the log is that of {logged}")
            }
            Self::OtherMethods { entry } => write!(
                f,
                "the checkpoint of entry {entry} was made under other methods"
            ),
            Self::OtherKind { entry, kind } => {
                write!(
                    f,
                    "entry {entry} of the log is a {kind:?}, which does not belong here"
                )
            }
            Self::Value { entry } => {
                write!(
                    f,
                    "the codec cannot read a value in entry {entry} of the log"
                )
            }
            Self::OtherCommit {
                entry,
                tick,
                logged,
                made,
            } => write!(
                f,
                "after entry {entry} of the log tick {tick} ran on commit {:?} and now on {:?}",
                Hex(logged),
                Hex(made)
            ),
            Self::Refused { entry, refusal } => {
                write!(f, "entry {entry} of the log is refused now: {refusal}")
            }
        }
    }
}
impl<E: fmt::Debug + fmt::Display + 'static> error::Error for Unmade<E> {
    fn source(&self) -> Option<&(dyn error::Error + 'static)> {
        match self {
            Self::Refused { refusal, .. } => refusal.source(),
            _ => None,
        }
    }
}
impl<E> From<Unread> for Unmade<E> {
    fn from(unread: Unread) -> Self {
        Self::Unread(unread)
    }
}
/// On demand, so that nothing runs which a learned graph does not need, and
/// bounded only by the budget for all of it.
pub(super) fn making(options: &Options, budget: Budget) -> Options {
    Options {
        operations: usize::MAX,
        evaluation: Evaluation::OnDemand,
        budget,
        ..options.clone()
    }
}
pub(super) fn refused<E>(entry: u64) -> impl Fn(Refusal<E>) -> Unmade<E> {
    move |refusal| Unmade::Refused { entry, refusal }
}
impl Log {
    /// Make the session again that this is the log of, with nothing computed
    /// yet: [`Session::settle`] or the next change does that. Every commit that
    /// it followed has to be in the store.
    ///
    /// The budget is for all of this together, apart from that of the options,
    /// which holds from the next call on.
    pub fn session<O, C>(
        &self,
        ops: O,
        codec: &C,
        store: &Store<'_>,
        options: Options,
        budget: Budget,
    ) -> Result<Session<O>, Unmade<O::Error>>
    where
        O: Operations,
        C: Codec<Value = O::Value>,
    {
        let start = self.start(|pin| Graph::is_there(store, pin), operation::named(&ops))?;
        let making = making(&options, budget);
        let mut session =
            self.session_until(self.entries.len(), &start, ops, codec, store, making)?;
        self.finish(&mut session, options)?;
        Ok(session)
    }
    /// The session as it was behind so many entries, still counting all calls as
    /// one.
    fn session_until<O, C>(
        &self,
        end: usize,
        start: &Start,
        ops: O,
        codec: &C,
        store: &Store<'_>,
        options: Options,
    ) -> Result<Session<O>, Unmade<O::Error>>
    where
        O: Operations,
        C: Codec<Value = O::Value>,
    {
        self.agree(Subject::Session, &ExecutionContract::of(&ops, codec))?;
        let mut session = match start.entry() {
            Some(entry) => self.held(entry, start, ops, codec, store, options)?,
            None => {
                let first = |e: Error| refused(0)(e.into());
                let graph = Graph::named(store, self.entries[0].commit()).map_err(first)?;
                Session::new(ops, &graph, options).map_err(refused(0))?
            }
        };
        session.make();
        let (from, compared) = (start.entry().unwrap_or(0), Compared::OrRefused);
        self.follow(from, end, codec, compared, |entry, fact| {
            let number = entry.number();
            let open = |pin| Graph::named(store, pin).map_err(|e| refused(number)(e.into()));
            let graph = open(session.revision())?;
            let done = match fact {
                Fact::Observe { tick, values } if tick == session.ticks() => {
                    session.observe(&graph, values)
                }
                Fact::Observe { .. } => return Err(Unread::Damaged { entry: number }.into()),
                Fact::Replace { tick, node, value } => session.intervene(&graph, tick, node, value),
                Fact::Withdraw { tick, node } => session.withdraw(&graph, tick, node),
                Fact::Reinstate { tick, node } => session.reinstate(&graph, tick, node),
                Fact::Revise { from, reason } => {
                    session.revise_from(&open(entry.commit())?, from, reason)
                }
                _ => return Err(other_kind(entry)),
            };
            done.map_err(refused(number))?;
            session.followed();
            Ok((session.ticks(), session.revision()))
        })?;
        Ok(session)
    }
    /// Make the evolution again that this is the log of. Every graph is learned
    /// again, which runs the editors and what they need. Nothing else is computed
    /// yet, as with [`Log::session`].
    ///
    /// Only the commits that the evolution started from have to be in the store.
    /// Those that it learned are put there. If it [started again](Evolution::rebase) from
    /// one that it had learned, and v0.9.0 left out what that one builds on, that is
    /// learned again first. See [`Unopened::Lacking`](crate::compute::Unopened::Lacking).
    ///
    /// The commit after each call is compared. That of every tick is compared too, as
    /// `Sessions::open_evolution` does, if the log comes from `tables::load` and all rows
    /// of ticks were there. One that differs is refused as [`Unmade::OtherCommit`].
    ///
    /// If it was [rebased](Evolution::rebase) or [learned again](Evolution::learn_again),
    /// this starts there with all evidence from before, and no earlier commit is compared.
    ///
    /// Without these rows, for example from [`Log::read`], an earlier tick can have
    /// learned another graph that nobody notices here, since only checkpoints and
    /// receipts name the [methods](Operations::methods). A save over the same name is
    /// refused then.
    pub fn evolution<O, C>(
        &self,
        ops: O,
        codec: &C,
        store: &mut Store<'_>,
        options: Options,
        budget: Budget,
    ) -> Result<Evolution<O>, Unmade<O::Error>>
    where
        O: Evolve,
        C: Codec<Value = O::Value>,
    {
        let end = self.entries.len();
        #[cfg(feature = "sqlite")]
        let mut budget = budget;
        #[cfg(feature = "sqlite")]
        let mended = self.mend(end, &ops, codec, store, &options, &mut budget)?;
        let start = self.start(|pin| Graph::is_there(store, pin), operation::named(&ops))?;
        let making = making(&options, budget);
        let compared = Compared::OrRefused;
        let evolution = self.evolution_until((end, compared), &start, ops, codec, store, making);
        let mut evolution = evolution?;
        self.finish(evolution.session_mut(), options)?;
        #[cfg(feature = "sqlite")]
        evolution.mended_with(mended);
        Ok(evolution)
    }
    /// See [`Log::session_until`].
    pub(super) fn evolution_until<O, C>(
        &self,
        (end, mut compared): (usize, Compared<'_>),
        start: &Start,
        ops: O,
        codec: &C,
        store: &mut Store<'_>,
        options: Options,
    ) -> Result<Evolution<O>, Unmade<O::Error>>
    where
        O: Evolve,
        C: Codec<Value = O::Value>,
    {
        self.agree(Subject::Evolution, &ExecutionContract::of(&ops, codec))?;
        let fresh = self.last_rebase(end)?;
        // Starting anew makes every earlier checkpoint void, except one before any tick,
        // from which there is nothing to take over.
        let held = start.entry();
        let held = held.filter(|held| fresh.is_none_or(|(entry, _)| entry < *held));
        let mut from = held.unwrap_or(0);
        let mut evolution = match (held, fresh) {
            (Some(entry), _) => {
                let session = self.held(entry, start, ops, codec, store, options)?;
                Evolution::with_commits(session, store, start.compared()).map_err(refused(entry))?
            }
            // Everything was learned anew there, so what was learned before says nothing.
            // It can come from a wrong result and need not be what is learned now.
            (None, Some((entry, base))) => {
                let stop = options.budget.stop.clone();
                let stop = || stop.as_ref().is_some_and(|stop| stop());
                let evidence = self.evidence(entry as usize + 1, codec, stop)?;
                let open = Graph::named(store, base).map_err(|e| refused(entry)(e.into()))?;
                // Without it the consumer is asked about every occurrence.
                let first = Graph::named(store, self.entries[0].commit()).ok();
                let session = Session::resume_anew(ops, first.as_ref(), &open, options, evidence);
                let session = session.map_err(refused(entry))?;
                let evolution = Evolution::with_commits(session, store, &[(0, base)]);
                let mut evolution = evolution.map_err(refused(entry))?;
                if let Err(refusal) = evolution.resume_from(store, 0) {
                    if let Refusal::Stranded(node) = refusal {
                        let tick = evolution.stranded_at(store, node);
                        let tick = tick.map_err(|e| refused(entry)(e.into()))?;
                        compared.has_no_place(tick, node);
                    }
                    return Err(refused(entry)(refusal));
                }
                let session = evolution.session();
                let (tick, made) = (session.ticks(), session.revision());
                compared.judge(&self.entries[entry as usize], tick, made)?;
                from = entry;
                evolution
            }
            (None, None) => {
                let first = |e: Error| refused(0)(e.into());
                let graph = Graph::named(store, self.entries[0].commit()).map_err(first)?;
                Evolution::new(ops, &graph, options).map_err(refused(0))?
            }
        };
        evolution.started_from(self.starts(end)?);
        evolution.session_mut().make();
        self.follow(from, end, codec, compared, |entry, fact| {
            let number = entry.number();
            let done = match fact {
                Fact::Observe { tick, values } if tick == evolution.session().ticks() => {
                    evolution.observe(store, values)
                }
                Fact::Observe { .. } => return Err(Unread::Damaged { entry: number }.into()),
                Fact::Replace { tick, node, value } => {
                    evolution.intervene(store, tick, node, value)
                }
                Fact::Withdraw { tick, node } => evolution.withdraw(store, tick, node),
                Fact::Reinstate { tick, node } => evolution.reinstate(store, tick, node),
                Fact::Rebase { base } => evolution.rebase(store, base),
                _ => return Err(other_kind(entry)),
            };
            done.map_err(refused(number))?;
            evolution.session_mut().followed();
            let session = evolution.session();
            Ok((session.ticks(), session.revision()))
        })?;
        Ok(evolution)
    }
    /// Compare with the rows that came with the log, and work as the caller wants
    /// from now on.
    fn finish<O: Operations>(
        &self,
        session: &mut Session<O>,
        options: Options,
    ) -> Result<(), Unmade<O::Error>> {
        for (tick, logged) in &self.ran {
            let made = session.revision_at(*tick).ok_or(Unread::Damaged {
                entry: self.last().number(),
            })?;
            if made != *logged {
                return Err(Unmade::OtherCommit {
                    entry: self.last().number(),
                    tick: *tick,
                    logged: *logged,
                    made,
                });
            }
        }
        let saved = self.saved_by(session);
        let standings = self.known(operation::named(session.operations()))?;
        session.made(options, saved, self.base(), standings);
        Ok(())
    }
    /// Where a session goes on: from the latest checkpoint that it can, with all
    /// earlier ones that count, so that what a call needs of an earlier tick is
    /// made again from the one before that.
    ///
    /// One that was made under other methods than these is passed over, and so is
    /// what builds on it.
    pub(in crate::compute) fn start<E>(
        &self,
        is_there: impl FnMut(Pin) -> Result<bool, Error>,
        methods: Option<Pin>,
    ) -> Result<Start, Unmade<E>> {
        let standings = self.known(methods)?;
        let Some((entry, commits)) = self.latest(&standings, u64::MAX, is_there, |_| false)? else {
            return Ok(Start::default());
        };
        let counts = |s: &&Standing| {
            s.entry <= entry && s.has_authority() && standings.held.contains_key(&s.entry)
        };
        let held = standings.all.iter().filter(counts).map(|s| s.entry);
        Ok(Start {
            held: held.collect(),
            commits,
            short: None,
        })
    }
    /// The latest checkpoint before an entry that a session can go on from, with
    /// the commit of every tick before it and of the one after it: it and those it
    /// builds on count and came with the log, and the store has their commits. If one
    /// could not be read just then, this is refused, since that says nothing about it.
    fn latest<E>(
        &self,
        standings: &Standings,
        before: u64,
        mut is_there: impl FnMut(Pin) -> Result<bool, Error>,
        lists: impl Fn(&Commits) -> bool,
    ) -> Result<Option<(u64, Commits)>, Unmade<E>> {
        let all = standings.all.iter().rev().map(|standing| standing.entry);
        for entry in all.filter(|entry| *entry < before) {
            let Some(commits) = self.commits_of(standings, entry) else {
                continue;
            };
            if lists(&commits) {
                return Ok(Some((entry, commits)));
            }
            let mut are_there = true;
            for (_, pin) in &commits {
                are_there = is_there(*pin).map_err(|e| refused(entry)(e.into()))?;
                if !are_there {
                    break;
                }
            }
            if are_there {
                return Ok(Some((entry, commits)));
            }
        }
        Ok(None)
    }
    /// The commits that a checkpoint and those it builds on name. None if one of them
    /// does not count or did not come with the log.
    fn commits_of(&self, standings: &Standings, entry: u64) -> Option<Commits> {
        let mut commits: Commits = vec![];
        for part in standings.chain(entry)?.iter().rev() {
            let own = &self.checkpoints.get(part)?.content.commits;
            // The commit for the tick to come can be another one by then.
            let from = own.first()?.0;
            commits.retain(|(tick, _)| *tick < from);
            commits.extend(own);
        }
        commits.dedup_by_key(|(_, pin)| *pin);
        Some(commits)
    }
    /// A session as its checkpoint has it. What was supplied comes from the
    /// entries before it, so a read further back and a change to an earlier tick
    /// find all they need.
    fn held<O, C>(
        &self,
        entry: u64,
        start: &Start,
        ops: O,
        codec: &C,
        store: &Store<'_>,
        options: Options,
    ) -> Result<Session<O>, Unmade<O::Error>>
    where
        O: Operations,
        C: Codec<Value = O::Value>,
    {
        let ticks = self.checkpoints[&entry].content.ticks;
        let evidence = self.evidence(entry as usize, codec, || false)?;
        if evidence.ticks() != ticks {
            return Err(Unread::Damaged { entry }.into());
        }
        let first = start.compared().first().ok_or(Unread::Damaged { entry })?;
        let graph = Graph::named(store, first.1).map_err(|e| refused(entry)(e.into()))?;
        let session = Session::resume(ops, &graph, options, evidence, None);
        let mut session = session.map_err(refused(entry))?;
        let done = match &start.short {
            Some(asked) => session.run_since(store, &start.commits, asked.clone()),
            None => session.run_on(store, &start.commits),
        };
        done.map_err(refused(entry))?;
        self.hold(start, &mut session, codec)?;
        Ok(session)
    }
    /// Take the results of these checkpoints over, where nothing is known.
    pub(in crate::compute) fn hold<O, C>(
        &self,
        start: &Start,
        session: &mut Session<O>,
        codec: &C,
    ) -> Result<(), Unmade<O::Error>>
    where
        O: Operations,
        C: Codec<Value = O::Value>,
    {
        for entry in start.held.iter().copied() {
            let taken = session.hold(codec, &self.checkpoints[&entry].content);
            taken.ok_or(Unmade::Value { entry })?;
        }
        Ok(())
    }
    /// The number of ticks before a checkpoint that is there.
    #[cfg(feature = "sqlite")]
    pub(in crate::compute) fn ticks_before(&self, entry: u64) -> u64 {
        self.checkpoints[&entry].content.ticks
    }
    /// What the entries before one supplied, without following what they led to.
    /// Asks before each whether to stop.
    pub(in crate::compute) fn evidence<C: Codec, E>(
        &self,
        end: usize,
        codec: &C,
        stop: impl Fn() -> bool,
    ) -> Result<Evidence<C::Value>, Unmade<E>> {
        let mut evidence = Evidence::default();
        for entry in &self.entries[1..end] {
            let number = entry.number();
            if stop() {
                return Err(refused(number)(Refusal::Stopped));
            }
            supply(&mut evidence, entry, codec, Evidence::push)?;
        }
        Ok(evidence)
    }
    /// Compute again what a checkpoint of a session holds, from the last one
    /// before it that has authority or from the beginning, and compare all of it.
    /// Give the receipt to [`Session::admit`].
    ///
    /// This follows only entries up to the checkpoint. Those behind it are read to
    /// find out which checkpoints count. It opens commits by their pins and has
    /// checkpoints by their digests. So the session can go on meanwhile, also in
    /// another process.
    ///
    /// The commits are those since the checkpoint that this one builds on, and the
    /// receipt of that one speaks for those before. So it can be lost: verifying
    /// then starts further back, and nobody goes on from this one. Its contract, its
    /// number of ticks and what it stands and builds on were compared with the log
    /// [as it was attached](Log::attach).
    ///
    /// The budget is for all of it. A checkpoint that is not in the log or did not
    /// come with it is refused as [`Unread::Damaged`] with its entry, and one that
    /// was made under other [methods](Operations::methods) than those of `ops` as
    /// [`Unmade::OtherMethods`]. Neither says anything about it.
    pub fn verify_session<O, C>(
        &self,
        entry: u64,
        ops: O,
        codec: &C,
        store: &Store<'_>,
        options: Options,
        budget: Budget,
    ) -> Result<Receipt, Unmade<O::Error>>
    where
        O: Operations,
        C: Codec<Value = O::Value>,
    {
        let (start, held) = self.claim(entry, store, operation::named(&ops), false)?;
        let making = making(&options, budget);
        let mut session = self.session_until(entry as usize, &start, ops, codec, store, making)?;
        let open = |pin| Graph::named(store, pin).map_err(|e| refused(entry)(e.into()));
        let graph = open(session.revision())?;
        let made = session.content(&graph, codec, 0).map_err(refused(entry))?;
        Ok(receipt(entry, &start, held, &made))
    }
    /// See [`Log::verify_session`]. Every graph since the start is learned again,
    /// and the commit of each tick is compared.
    ///
    /// If other graphs come out than those that were learned, that is what the receipt
    /// says. So is it if the log then says something that the right graph has no place
    /// for, and cannot be followed to the end. What the evolution was before it last
    /// started from a commit again says nothing about the checkpoint. If the evidence from
    /// before has no place on the graphs learned from there, the finding names it.
    ///
    /// **This does not check the graphs before the checkpoint that it starts from,** only that
    /// the store lists them. They count by the receipt of that one. An audit of the
    /// repository reads and compares every object.
    ///
    /// It first tries to do without them. If a tick from before turns out to be needed, for
    /// example because a use with a longer delay was learned, it begins again and goes over all
    /// of them. It also does so before it says that there is a difference, and before it
    /// refuses, unless the caller stopped it. Each attempt has the whole budget and asks the stop
    /// function, so the physical work can be up to twice what the budget allows. The logical work
    /// is that of one attempt, and what is found is the same. If a commit is not in the store,
    /// the first attempt can have learned it again. The receipt can then name a later checkpoint
    /// that counts as the one that it started from.
    pub fn verify_evolution<O, C>(
        &self,
        entry: u64,
        ops: O,
        codec: &C,
        store: &mut Store<'_>,
        options: Options,
        budget: Budget,
    ) -> Result<Receipt, Unmade<O::Error>>
    where
        O: Evolve,
        C: Codec<Value = O::Value>,
    {
        self.checkpoints
            .get(&entry)
            .ok_or(Unread::Damaged { entry })?;
        #[cfg(feature = "sqlite")]
        let mut budget = budget;
        #[cfg(feature = "sqlite")]
        self.mend(entry as usize, &ops, codec, store, &options, &mut budget)?;
        // Most often nothing asks for a tick before the checkpoint that this starts from. Only
        // what is computed there tells, so this tries it, with all of the budget.
        let tried = (options.clone(), budget.clone());
        let borrowed = Borrowed(&ops);
        let tried = self.verified(entry, borrowed, codec, store, tried, true)?;
        if let Some(made) = tried.counts() {
            return made;
        }
        match self.verified(entry, ops, codec, store, (options, budget), false)? {
            Verified::Done(made) => made,
            // Nothing is left out here.
            Verified::LacksPast => Err(Unread::Damaged { entry }.into()),
        }
    }
    /// Make a checkpoint again. The short way knows no tick before the one that it starts from.
    pub(super) fn verified<O, C>(
        &self,
        entry: u64,
        ops: O,
        codec: &C,
        store: &mut Store<'_>,
        (options, budget): (Options, Budget),
        is_short: bool,
    ) -> Result<Verified<O::Error>, Unmade<O::Error>>
    where
        O: Evolve,
        C: Codec<Value = O::Value>,
    {
        let (start, held) = self.claim(entry, store, operation::named(&ops), is_short)?;
        let made = self.remade(entry, ops, codec, store, (options, budget), (&start, held));
        // Whatever came of it, a refusal too, can be due to what was not there.
        let asked = start
            .short
            .as_ref()
            .is_some_and(|asked| asked.load(Relaxed));
        Ok(match asked {
            true => Verified::LacksPast,
            false => Verified::Done(made),
        })
    }
    fn remade<O, C>(
        &self,
        entry: u64,
        ops: O,
        codec: &C,
        store: &mut Store<'_>,
        (options, budget): (Options, Budget),
        (start, held): (&Start, &Checkpoint),
    ) -> Result<Receipt, Unmade<O::Error>>
    where
        O: Evolve,
        C: Codec<Value = O::Value>,
    {
        let end = entry as usize;
        let making = making(&options, budget);
        let mut first = None;
        let made = self.evolution_until(
            (end, Compared::Noted(&mut first)),
            start,
            ops,
            codec,
            store,
            making,
        );
        let mut evolution = match (made, first) {
            (Ok(evolution), _) => evolution,
            (Err(Unmade::Refused { refusal, .. }), Some(finding)) if has_no_place(&refusal) => {
                return Ok(receipt_of(entry, start, held, Some(finding)));
            }
            (Err(why), _) => return Err(why),
        };
        let session = evolution.session_mut();
        let open = |pin| Graph::named(store, pin).map_err(|e| refused(entry)(e.into()));
        let graph = open(session.revision())?;
        let made = session.content(&graph, codec, 0).map_err(refused(entry))?;
        Ok(receipt(entry, start, held, &made))
    }
    /// What a checkpoint says, and where verifying it can start.
    fn claim<E>(
        &self,
        entry: u64,
        store: &Store<'_>,
        methods: Option<Pin>,
        is_short: bool,
    ) -> Result<(Start, &Checkpoint), Unmade<E>> {
        let held = self.checkpoints.get(&entry);
        let held = held.ok_or(Unread::Damaged { entry })?;
        if held.content.methods != methods {
            return Err(Unmade::OtherMethods { entry });
        }
        // The receipt names one checkpoint, so it must not rest on another.
        let is_there = |pin| Graph::is_there(store, pin);
        let lists = |commits: &Commits| {
            is_short && store.lists(commits.iter().map(|(_, pin)| *pin).collect())
        };
        let start = self.latest(&self.known(methods)?, entry, is_there, lists)?;
        let start = start.map_or_else(Start::default, |(entry, commits)| Start {
            held: vec![entry],
            commits,
            short: is_short.then(Arc::default),
        });
        Ok((start, held))
    }
    /// Whether this is asked of the right log, and every contract in it is this one.
    /// Asked before any value is decoded, since another codec can read the same bytes
    /// as other values.
    pub(in crate::compute) fn agree<E>(
        &self,
        subject: Subject,
        given: &ExecutionContract,
    ) -> Result<(), Unmade<E>> {
        let logged = self.begin.subject;
        if logged != subject {
            return Err(Unmade::Subject { logged });
        }
        same(0, &self.begin.contract, given)?;
        for entry in &self.entries[1..] {
            if entry.kind() == Kind::Contract {
                if let Fact::Contract(logged) = entry.fact()? {
                    same(entry.number(), &logged, given)?;
                }
            }
        }
        Ok(())
    }
    /// Go through the entries behind one up to an end. Each has to lead to the
    /// commit that it names.
    fn follow<C: Codec, E>(
        &self,
        start: u64,
        end: usize,
        codec: &C,
        mut compared: Compared<'_>,
        mut call: impl FnMut(&Entry, Fact<C::Value>) -> Result<(u64, Pin), Unmade<E>>,
    ) -> Result<(), Unmade<E>> {
        for entry in &self.entries[start as usize + 1..end] {
            let number = entry.number();
            let fact = entry.fact()?.with(|bytes| codec.decode(bytes));
            let fact = fact.ok_or(Unmade::Value { entry: number })?;
            // Its contract was compared before anything was decoded, and a
            // checkpoint changes nothing.
            if matches!(
                fact,
                Fact::Contract(_) | Fact::Checkpoint { .. } | Fact::Verified(_)
            ) {
                continue;
            }
            let (tick, made) = call(entry, fact)?;
            compared.judge(entry, tick, made)?;
        }
        Ok(())
    }
    /// Every commit that an evolution started from before an end, the first one included.
    pub(super) fn starts(&self, end: usize) -> Result<Vec<Pin>, Unread> {
        let mut all = vec![self.entries[0].commit()];
        for entry in &self.entries[1..end] {
            all.extend(entry.base()?);
        }
        Ok(all)
    }
    /// The last entry before an end with which an evolution started from a commit again,
    /// and that commit.
    pub(super) fn last_rebase(&self, end: usize) -> Result<Option<(u64, Pin)>, Unread> {
        for entry in self.entries[1..end].iter().rev() {
            if let Some(base) = entry.base()? {
                return Ok(Some((entry.number(), base)));
            }
        }
        Ok(None)
    }
}
impl Entry {
    /// The commit that an evolution started from again with this entry.
    pub(super) fn base(&self) -> Result<Option<Pin>, Unread> {
        if self.kind() != Kind::Rebase {
            return Ok(None);
        }
        Ok(match self.fact()? {
            Fact::Rebase { base } => Some(base),
            _ => None,
        })
    }
}
impl Compared<'_> {
    /// Evidence that was there when the evolution started from a commit again has no place
    /// now. Whoever wrote that entry had one for it, on another graph.
    fn has_no_place(&mut self, tick: Option<u64>, node: Id) {
        if let (Self::Noted(first), Some(tick)) = (self, tick) {
            first.get_or_insert(Finding::Result { tick, node });
        }
    }
    fn judge<E>(&mut self, entry: &Entry, tick: u64, made: Pin) -> Result<(), Unmade<E>> {
        let held = entry.commit();
        if made == held {
            return Ok(());
        }
        match self {
            Self::Noted(first) => {
                first.get_or_insert(Finding::OtherCommit { tick, held, made });
                Ok(())
            }
            Self::OrRefused => Err(Unmade::OtherCommit {
                entry: entry.number(),
                tick,
                logged: held,
                made,
            }),
        }
    }
}
/// What becomes of an entry that leads to another commit than the one that it names.
pub(super) enum Compared<'f> {
    /// The log is not followed any further.
    OrRefused,
    /// The first one since the evolution last started from a commit is kept here.
    Noted(&'f mut Option<Finding>),
}
/// Whether something was accepted on one graph and has no place on another. Anything
/// else, such as a budget, says nothing about the graph.
fn has_no_place<E>(refusal: &Refusal<E>) -> bool {
    matches!(
        refusal,
        Refusal::Absent(_)
            | Refusal::Stranded(_)
            | Refusal::Foreign { .. }
            | Refusal::Graph(Error::Missing | Error::Invalid)
    )
}
/// Why an entry supplies nothing.
pub(in crate::compute) enum Unsupplied {
    Unread(Unread),
    /// The codec does not understand a value.
    Value {
        entry: u64,
    },
}
impl From<Unread> for Unsupplied {
    fn from(unread: Unread) -> Self {
        Self::Unread(unread)
    }
}
impl<E> From<Unsupplied> for Unmade<E> {
    fn from(why: Unsupplied) -> Self {
        match why {
            Unsupplied::Unread(unread) => Self::Unread(unread),
            Unsupplied::Value { entry } => Self::Value { entry },
        }
    }
}
/// Put what an entry supplied behind what those before it did, without following what it
/// led to. What it observed goes to `observe`.
pub(super) fn supply<C: Codec>(
    evidence: &mut Evidence<C::Value>,
    entry: &Entry,
    codec: &C,
    observe: impl FnOnce(&mut Evidence<C::Value>, Tick<C::Value>),
) -> Result<(), Unsupplied> {
    let number = entry.number();
    let fact = entry
        .fact()?
        .with(|bytes| codec.decode(bytes).map(Arc::new));
    let (place, correction) = match fact.ok_or(Unsupplied::Value { entry: number })? {
        Fact::Observe { tick, values } if tick == evidence.ticks() => {
            // Nobody else has these, as they were just decoded.
            let values = values.into_iter();
            let values = values.map(|(id, value)| Some((id, Arc::into_inner(value)?)));
            let values: Option<Tick<C::Value>> = values.collect();
            observe(evidence, values.ok_or(Unread::Damaged { entry: number })?);
            return Ok(());
        }
        Fact::Observe { .. } => return Err(Unread::Damaged { entry: number }.into()),
        Fact::Replace { tick, node, value } => ((tick, node), Correction::Replace(value)),
        Fact::Withdraw { tick, node } => ((tick, node), Correction::Withdraw(true)),
        Fact::Reinstate { tick, node } => ((tick, node), Correction::Withdraw(false)),
        Fact::ObserveLate { .. } => {
            let kind = entry.kind();
            return Err(Unread::Unsupported {
                entry: number,
                kind,
            }
            .into());
        }
        // These supply nothing. Somebody else knows the commits.
        Fact::Begin(_)
        | Fact::Revise { .. }
        | Fact::Rebase { .. }
        | Fact::Contract(_)
        | Fact::Checkpoint { .. }
        | Fact::Verified(_) => return Ok(()),
    };
    evidence.correct(place, correction);
    Ok(())
}
/// Where following a log starts. By default that is the beginning.
#[derive(Default)]
pub(in crate::compute) struct Start {
    /// The entries of checkpoints whose results hold, the oldest first. It starts
    /// from the last one.
    pub(super) held: Vec<u64>,
    /// The commits of all ticks before that one, and of the one after it.
    pub commits: Commits,
    /// Set if nothing before the last two of them is looked at, and then whether somebody
    /// needed that. See [`crate::compute::past`].
    pub short: Option<Arc<AtomicBool>>,
}
/// What came of making a checkpoint again.
pub(super) enum Verified<E> {
    Done(Result<Receipt, Unmade<E>>),
    /// It needed a tick that this way does not know, so nothing counts that it found.
    LacksPast,
}
impl<E> Verified<E> {
    /// What counts of the way that knows no earlier tick: that there is no difference, and
    /// that the caller stopped it. **A finding refutes a checkpoint and a refusal leaves it
    /// without a receipt,** so neither is given out before the other way has come to it too.
    ///
    /// Do not let more of it count because the two ways agree in every test. If the delays that
    /// it starts with were too short, this way would find differences that are not there, and
    /// nothing else would hold them back.
    pub(super) fn counts(self) -> Option<Result<Receipt, Unmade<E>>> {
        match self {
            Self::Done(made) => Some(made).filter(|made| match made {
                Ok(receipt) => receipt.finding.is_none(),
                Err(Unmade::Refused { refusal, .. }) => matches!(refusal, Refusal::Stopped),
                Err(_) => false,
            }),
            Self::LacksPast => None,
        }
    }
}
impl Start {
    /// The commits that have to be compared.
    fn compared(&self) -> &[(u64, Pin)] {
        let from = match self.short {
            Some(_) => self.commits.len().saturating_sub(2),
            None => 0,
        };
        &self.commits[from..]
    }
    pub fn entry(&self) -> Option<u64> {
        self.held.last().copied()
    }
}
/// The first tick of each run and the commit it is on.
pub(in crate::compute) type Commits = Vec<(u64, Pin)>;
/// Compare a checkpoint with what the log led to.
fn receipt(entry: u64, start: &Start, held: &Checkpoint, made: &Content) -> Receipt {
    let ticks = held.content.ticks;
    let commits = &held.content.commits;
    // Reading and attaching it has seen that these reach from the one that it
    // builds on to the tick to come.
    let first = commits.first().map_or(0, |(tick, _)| *tick);
    let other_commit = (first..=ticks).find_map(|tick| {
        let pair = commit_at(commits, tick).zip(commit_at(&made.commits, tick));
        let (held, made) = pair.filter(|(held, made)| held != made)?;
        Some(Finding::OtherCommit { tick, held, made })
    });
    let (is, was) = (&made.results, &held.content.results);
    let other_result = || {
        let mut places = is.keys().chain(was.keys());
        let (tick, node) = *places.find(|place| is.get(place) != was.get(place))?;
        Some(Finding::Result { tick, node })
    };
    receipt_of(entry, start, held, other_commit.or_else(other_result))
}
fn receipt_of(entry: u64, start: &Start, held: &Checkpoint, finding: Option<Finding>) -> Receipt {
    Receipt {
        entry,
        checkpoint: held.digest(),
        from: start.entry().unwrap_or(0),
        finding,
        methods: held.content.methods,
        by: concat!("knotrail ", env!("CARGO_PKG_VERSION")).into(),
    }
}
fn same<E>(
    entry: u64,
    logged: &ExecutionContract,
    given: &ExecutionContract,
) -> Result<(), Unmade<E>> {
    match logged == given {
        true => Ok(()),
        false => Err(Unmade::Contract {
            entry,
            logged: Box::new(*logged),
            given: Box::new(*given),
        }),
    }
}
/// A kind that this version can follow elsewhere, or not at all.
fn other_kind<E>(entry: &Entry) -> Unmade<E> {
    let (entry, kind) = (entry.number(), entry.kind());
    match kind {
        Kind::ObserveLate => Unread::Unsupported { entry, kind }.into(),
        _ => Unmade::OtherKind { entry, kind },
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    /// Entries name only the commit for the next tick, so nothing else notices a
    /// commit in between that a correction led to and that is another one now.
    #[test]
    fn a_receipt_names_the_first_tick_on_another_commit() {
        let content = |commits: &[(u64, u8)]| Content {
            contract: ExecutionContract {
                operations: [1; 32],
                codec: [2; 32],
                numerics: None,
            },
            methods: None,
            ticks: 4,
            commits: commits
                .iter()
                .map(|(tick, pin)| (*tick, [*pin; 32]))
                .collect(),
            results: BTreeMap::new(),
        };
        let held = Checkpoint::new((7, [0; 32]), None, content(&[(0, 1), (2, 2), (4, 3)]));
        let of = |made| receipt(8, &Start::default(), &held, &content(made)).finding;
        assert_eq!(of(&[(0, 1), (2, 2), (4, 3)]), None);
        for (made, tick, is, was) in [
            (&[(0, 1), (3, 2), (4, 3)][..], 2, 1, 2),
            (&[(0, 1), (2, 5), (3, 2), (4, 3)], 2, 5, 2),
            (&[(0, 1), (2, 2)], 4, 2, 3),
        ] {
            let finding = Finding::OtherCommit {
                tick,
                held: [was; 32],
                made: [is; 32],
            };
            assert_eq!(of(made), Some(finding));
        }
    }
}
