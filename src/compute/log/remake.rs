//! A session or an evolution from its log.
use super::{Contract, Entry, Fact, Kind, Log, Unread};
use crate::{
    compute::{
        Budget, Codec, Evaluation, Evolution, Evolve, Operations, Options, Refusal, Session,
    },
    ordered2::{Graph, Store},
    Error, Hex, Pin,
};
use std::{error, fmt};

/// Why a log did not become a session again.
#[derive(Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Unmade<E> {
    /// The log itself cannot be read or followed.
    Unread(Unread),
    /// Another contract held at this entry than the one given.
    Contract {
        /// The number of the entry that names it.
        entry: u64,
        /// The one in the log.
        logged: Box<Contract>,
        /// The one that the caller has.
        given: Box<Contract>,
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
        /// The commit that the entry names.
        logged: Pin,
        /// The commit that came out now.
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
                let parts = [
                    ("operations", logged.operations != given.operations),
                    ("codec", logged.codec != given.codec),
                    ("numerics", logged.numerics != given.numerics),
                ];
                write!(f, "entry {entry} of the log names another contract:")?;
                let other = parts.iter().filter(|(_, is_other)| *is_other);
                other
                    .into_iter()
                    .try_for_each(|(part, _)| write!(f, " {part}"))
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
                logged,
                made,
            } => write!(
                f,
                "entry {entry} of the log led to commit {:?} and now to {:?}",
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
        contract: &Contract,
        store: &Store<'_>,
        options: Options,
        budget: Budget,
    ) -> Result<Session<O>, Unmade<O::Error>>
    where
        O: Operations,
        C: Codec<Value = O::Value>,
    {
        self.agree(&ops, contract)?;
        let first = |e: Error| refused(0)(e.into());
        let graph = Graph::open(store, self.entries[0].commit()).map_err(first)?;
        let session = Session::new(ops, &graph, making(&options, budget));
        let mut session = session.map_err(refused(0))?;
        session.make();
        self.follow(codec, contract, |entry, fact| {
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
        session.made(options, saved);
        Ok(session)
    }
    /// Make the evolution again that this is the log of. Every graph is learned
    /// again, which runs the editors and what they need. Nothing else is computed
    /// yet, as with [`Log::session`].
    ///
    /// Only the commits that the evolution started from have to be in the store.
    /// Those that it learned are put there.
    pub fn evolution<O, C>(
        &self,
        ops: O,
        codec: &C,
        contract: &Contract,
        store: &mut Store<'_>,
        options: Options,
        budget: Budget,
    ) -> Result<Evolution<O>, Unmade<O::Error>>
    where
        O: Evolve,
        C: Codec<Value = O::Value>,
    {
        self.agree(&ops, contract)?;
        let first = |e: Error| refused(0)(e.into());
        let graph = Graph::open(store, self.entries[0].commit()).map_err(first)?;
        let evolution = Evolution::new(ops, &graph, making(&options, budget));
        let mut evolution = evolution.map_err(refused(0))?;
        evolution.session_mut().make();
        self.follow(codec, contract, |entry, fact| {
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
        evolution.session_mut().made(options, saved);
        Ok(evolution)
    }
    /// Whether the operations are those of the contract, and it is that of the
    /// log.
    fn agree<O: Operations>(&self, ops: &O, contract: &Contract) -> Result<(), Unmade<O::Error>> {
        let given = Contract {
            operations: ops.version(),
            ..contract.clone()
        };
        same(0, contract, &given)?;
        same(0, &self.begin.contract, &given)
    }
    /// Go through all entries behind the first. Each has to lead to the commit
    /// that it names.
    fn follow<C: Codec, E>(
        &self,
        codec: &C,
        contract: &Contract,
        mut call: impl FnMut(&Entry, Fact<C::Value>) -> Result<Pin, Unmade<E>>,
    ) -> Result<(), Unmade<E>> {
        for entry in &self.entries[1..] {
            let number = entry.number();
            let fact = entry.fact()?.with(|bytes| codec.decode(bytes));
            let made = match fact.ok_or(Unmade::Value { entry: number })? {
                Fact::Contract(logged) => {
                    same(number, &logged, contract)?;
                    continue;
                }
                fact => call(entry, fact)?,
            };
            if made != entry.commit() {
                return Err(Unmade::OtherCommit {
                    entry: number,
                    logged: entry.commit(),
                    made,
                });
            }
        }
        Ok(())
    }
}
fn same<E>(entry: u64, logged: &Contract, given: &Contract) -> Result<(), Unmade<E>> {
    match logged == given {
        true => Ok(()),
        false => Err(Unmade::Contract {
            entry,
            logged: Box::new(logged.clone()),
            given: Box::new(given.clone()),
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
