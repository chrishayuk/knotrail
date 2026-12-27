//! A session or an evolution from its log.
use super::{Entry, Fact, Kind, Log, Unread};
#[cfg(feature = "sqlite")]
use crate::compute::evidence::{Correction, Evidence};
use crate::{
    compute::{
        Budget, Codec, Evaluation, Evolution, Evolve, ExecutionContract, Operations, Options,
        Refusal, Session,
    },
    ordered2::{Graph, Store},
    Error, Hex, Pin,
};
#[cfg(feature = "sqlite")]
use std::sync::Arc;
use std::{error, fmt};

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
fn making(options: &Options, budget: Budget) -> Options {
    Options {
        operations: usize::MAX,
        evaluation: Evaluation::OnDemand,
        budget,
        ..options.clone()
    }
}
fn refused<E>(entry: u64) -> impl Fn(Refusal<E>) -> Unmade<E> {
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
        self.agree(&ExecutionContract::of(&ops, codec))?;
        let first = |e: Error| refused(0)(e.into());
        let graph = Graph::open(store, self.entries[0].commit()).map_err(first)?;
        let session = Session::new(ops, &graph, making(&options, budget));
        let mut session = session.map_err(refused(0))?;
        session.make();
        self.follow(codec, |entry, fact| {
            let number = entry.number();
            let open = |pin| Graph::open(store, pin).map_err(|e| refused(number)(e.into()));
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
            Ok(session.revision())
        })?;
        let saved = self.saved_by(&session);
        session.made(options, saved, self.base());
        Ok(session)
    }
    /// Make the evolution again that this is the log of. Every graph is learned
    /// again, which runs the editors and what they need. Nothing else is computed
    /// yet, as with [`Log::session`].
    ///
    /// Only the commits that the evolution started from have to be in the store.
    /// Those that it learned are put there.
    ///
    /// Only the commit after each call is compared, and the log names no
    /// [methods](Operations::methods). So under others an earlier tick can have learned
    /// another graph that nobody notices here. `Sessions::open_evolution` compares
    /// every tick, and a save over the same name is refused then.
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
        self.agree(&ExecutionContract::of(&ops, codec))?;
        let first = |e: Error| refused(0)(e.into());
        let graph = Graph::open(store, self.entries[0].commit()).map_err(first)?;
        let evolution = Evolution::new(ops, &graph, making(&options, budget));
        let mut evolution = evolution.map_err(refused(0))?;
        evolution.session_mut().make();
        self.follow(codec, |entry, fact| {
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
            Ok(evolution.session().revision())
        })?;
        let saved = self.saved_by(evolution.session());
        evolution.session_mut().made(options, saved, self.base());
        Ok(evolution)
    }
    /// Everything that the log says was observed and corrected.
    #[cfg(feature = "sqlite")]
    pub(in crate::compute) fn evidence<C: Codec, E>(
        &self,
        codec: &C,
        stop: impl Fn() -> bool,
    ) -> Result<Evidence<C::Value>, Unmade<E>> {
        let mut evidence = Evidence::default();
        for entry in &self.entries[1..] {
            let number = entry.number();
            if stop() {
                return Err(refused(number)(Refusal::Stopped));
            }
            let fact = entry
                .fact()?
                .with(|bytes| codec.decode(bytes).map(Arc::new));
            let (place, correction) = match fact.ok_or(Unmade::Value { entry: number })? {
                Fact::Observe { tick, values } if tick == evidence.ticks() => {
                    evidence.observations.push(values.into_iter().collect());
                    continue;
                }
                Fact::Observe { .. } => return Err(Unread::Damaged { entry: number }.into()),
                Fact::Replace { tick, node, value } => ((tick, node), Correction::Replace(value)),
                Fact::Withdraw { tick, node } => ((tick, node), Correction::Withdraw(true)),
                Fact::Reinstate { tick, node } => ((tick, node), Correction::Withdraw(false)),
                Fact::Revise { .. } | Fact::Rebase { .. } | Fact::Contract(_) => continue,
                _ => return Err(other_kind(entry)),
            };
            evidence.correct(place, correction);
        }
        Ok(evidence)
    }
    /// Whether every contract in the log is this one. Asked before any value is
    /// decoded, since another codec can read the same bytes as other values.
    pub(in crate::compute) fn agree<E>(&self, given: &ExecutionContract) -> Result<(), Unmade<E>> {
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
    /// Go through all entries behind the first. Each has to lead to the commit
    /// that it names.
    fn follow<C: Codec, E>(
        &self,
        codec: &C,
        mut call: impl FnMut(&Entry, Fact<C::Value>) -> Result<Pin, Unmade<E>>,
    ) -> Result<(), Unmade<E>> {
        let mut ticks = 0;
        for entry in &self.entries[1..] {
            let number = entry.number();
            ticks += u64::from(entry.kind() == Kind::Observe);
            let fact = entry.fact()?.with(|bytes| codec.decode(bytes));
            let fact = fact.ok_or(Unmade::Value { entry: number })?;
            // Its contract was compared before anything was decoded.
            if matches!(fact, Fact::Contract(_)) {
                continue;
            }
            let made = call(entry, fact)?;
            if made != entry.commit() {
                return Err(Unmade::OtherCommit {
                    entry: number,
                    tick: ticks,
                    logged: entry.commit(),
                    made,
                });
            }
        }
        Ok(())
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
