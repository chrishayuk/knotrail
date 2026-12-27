//! The sessions that are compared, and what is done to each of them.
use crate::{
    model::Model,
    ops::{Bytes, Ops},
    steps::{Attack, Bound, Change},
    view::{capture, trace_of, View},
};
use knotrail::{
    compute::{Archive, Budget, Evaluation, Options, Refusal, Session, Work},
    ordered2::{commit, Graph, Store},
    snapshot::{Id, Pin},
};
use std::{
    collections::BTreeMap,
    fmt::Debug,
    path::PathBuf,
    sync::{
        atomic::{AtomicU64, Ordering::Relaxed},
        Arc,
    },
};

const SAVED: &str = "history";
const UNSAVED: &str = "the archive has no session under the name it was saved by";
const OPEN: &str = "open its archive";
const SAVE: &str = "save itself";
const RESUME: &str = "resume from its archive";
const SETTLE: &str = "settle";
const DEMAND: &str = "establish one result on demand";
const RELEASE: &str = "release results";
const SKIP: &str = "skip provenance";
const UNSKIPPED: &str = "would not skip provenance, as if undelayed uses formed a cycle";
/// More than any pass of these histories examines.
pub const OPERATIONS: usize = 1 << 20;

pub type Outcome<T> = Result<T, String>;
pub type Refused = Refusal<&'static str>;

pub fn text(error: impl Debug) -> String {
    format!("{error:?}")
}
/// Says what was being done when something failed.
pub fn during<E: Debug>(doing: &str) -> impl Fn(E) -> String + '_ {
    move |error| format!("failed to {doing}: {error:?}")
}
/// Make a change in a session or in a probe. The first graph is the one that
/// is followed, the second the one that a revision leads to.
macro_rules! act {
    ($engine:expr, $now:expr, $next:expr, $change:expr) => {
        match $change {
            Change::Observe(values) => {
                let values = values.iter().map(|(node, value)| (*node, *value));
                $engine.observe($now, values)
            }
            Change::Intervene { tick, node, value } => {
                $engine.intervene($now, *tick, *node, *value)
            }
            Change::Withdraw { tick, node } => $engine.withdraw($now, *tick, *node),
            Change::Reinstate { tick, node } => $engine.reinstate($now, *tick, *node),
            Change::Revise(_) | Change::Cycle(_) => $engine.revise($next),
        }
    };
}
pub(crate) use act;

/// The store with every commit of a history.
pub struct Arena {
    pub store: Store<'static>,
    pins: BTreeMap<Model, Pin>,
    order: Vec<Pin>,
}
impl Arena {
    pub fn new(first: &Model) -> Outcome<(Self, Pin)> {
        let mut store = Store::new();
        let edits = first.edits(None, false).map_err(text)?;
        let prepared = commit(&store, &[], &edits).map_err(text)?;
        let pin = prepared.admit(&mut store).map_err(text)?;
        let arena = Self {
            store,
            pins: BTreeMap::from([(first.clone(), pin)]),
            order: vec![pin],
        };
        Ok((arena, pin))
    }
    /// The commit of a graph: the one made for it before, or a new child of
    /// the given commit.
    pub fn commit(&mut self, tip: Pin, from: &Model, to: &Model, fine: bool) -> Outcome<Pin> {
        if let Some(pin) = self.pins.get(to) {
            return Ok(*pin);
        }
        let edits = to.edits(Some(from), fine).map_err(text)?;
        let prepared = commit(&self.store, &[tip], &edits).map_err(text)?;
        let pin = prepared.admit(&mut self.store).map_err(text)?;
        self.pins.insert(to.clone(), pin);
        self.order.push(pin);
        Ok(pin)
    }
    pub fn graph(&self, pin: Pin) -> Outcome<Graph<'_>> {
        Graph::open(&self.store, pin).map_err(text)
    }
    pub fn first(&self) -> Pin {
        self.order[0]
    }
    /// Which commit of the history this is, counting from one.
    pub fn number(&self, pin: &Pin) -> Option<usize> {
        Some(self.order.iter().position(|made| made == pin)? + 1)
    }
}
/// What happened to the sessions of a history besides the steps themselves.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Trials {
    pub probes: u64,
    pub refused: u64,
    pub stopped: u64,
    pub lazy: u64,
    pub released: u64,
    pub restarts: u64,
}
/// One session and how it is treated.
pub struct Contender {
    pub name: &'static str,
    pub session: Session<Ops>,
    /// Stops where a value stays the same and keeps only some provenance.
    pub skips: bool,
    /// Gets probes, refusals and stops before each change.
    pub is_attacked: bool,
    /// Is saved and resumed where a step says so.
    pub restarts: bool,
    /// How it works between the attempts of a step.
    pub options: Options,
    pub file: PathBuf,
}
impl Contender {
    pub fn skip(&mut self, graph: &Graph<'_>) -> Outcome<()> {
        match self.session.skip_provenance(graph) {
            Ok(true) => Ok(()),
            Ok(false) => Err(UNSKIPPED.into()),
            Err(refusal) => Err(during(SKIP)(refusal)),
        }
    }
    /// Save, forget everything and continue from the file.
    pub fn restart(&mut self, store: &Store<'_>, graph: &Graph<'_>, capacity: u64) -> Outcome<()> {
        let archive = Archive::open(&self.file, Bytes, capacity).map_err(during(OPEN))?;
        archive.save(SAVED, &self.session).map_err(during(SAVE))?;
        drop(archive);
        // Another process would open the file anew.
        let archive = Arc::new(Archive::open(&self.file, Bytes, capacity).map_err(during(OPEN))?);
        let ops = Ops { all_history: false };
        let resumed = archive.resume(SAVED, ops, store, self.options.clone());
        self.session = resumed.map_err(during(RESUME))?.ok_or(UNSAVED)?;
        self.session.settle(graph).map_err(during(SETTLE))?;
        match self.skips {
            true => self.skip(graph),
            false => Ok(()),
        }
    }
    /// Check that a session is as it was before something that it took back.
    pub fn is_as(&self, before: &View, model: &Model, after: &str) -> Outcome<()> {
        match trace_of(before, &capture(&self.session, model)) {
            Some(trace) => Err(format!("is not as it was: {after} left a trace at {trace}")),
            None => Ok(()),
        }
    }
    /// Make a change, after an attempt that may be refused or stopped. Such an
    /// attempt must leave the session as it was. Returns what the change came
    /// to in the end.
    pub fn attempt(
        &mut self,
        model: &Model,
        (now, next): (&Graph<'_>, &Graph<'_>),
        change: &Change,
        attack: Attack,
        trials: &mut Trials,
    ) -> Outcome<Result<(), Refused>> {
        let unlimited = || Budget::UNLIMITED;
        let budget = match attack {
            Attack::Nothing => return Ok(act!(self.session, now, next, change).map(drop)),
            Attack::Lazy(place) => {
                trials.lazy += 1;
                return self.lazily(model, (now, next), change, place);
            }
            Attack::Release(before) => {
                trials.released += 1;
                let done = act!(self.session, now, next, change).map(drop);
                if done.is_ok() {
                    let before = before % (self.session.ticks() + 1);
                    self.session
                        .release(next, before)
                        .map_err(during(RELEASE))?;
                    self.session.settle(next).map_err(during(SETTLE))?;
                }
                return Ok(done);
            }
            Attack::Logical(bound, most) => Budget {
                logical: work(bound, most),
                ..unlimited()
            },
            Attack::Physical(bound, most) => Budget {
                physical: work(bound, most),
                ..unlimited()
            },
            Attack::Stop(after) => {
                let asked = AtomicU64::new(0);
                Budget {
                    stop: Some(Arc::new(move || asked.fetch_add(1, Relaxed) >= after)),
                    ..unlimited()
                }
            }
        };
        let before = capture(&self.session, model);
        self.session
            .change_options(|options| options.budget = budget);
        let first = act!(self.session, now, next, change).map(drop);
        self.session
            .change_options(|options| options.budget = unlimited());
        match first {
            Err(Refusal::Budget(..)) => trials.refused += 1,
            Err(Refusal::Stopped) => trials.stopped += 1,
            done => return Ok(done),
        }
        self.is_as(&before, model, "a refused or stopped call")?;
        Ok(act!(self.session, now, next, change).map(drop))
    }
    /// On demand: the change is only marked, then one place is asked for, then
    /// everything else.
    fn lazily(
        &mut self,
        model: &Model,
        (now, next): (&Graph<'_>, &Graph<'_>),
        change: &Change,
        place: Option<(u64, u64)>,
    ) -> Outcome<Result<(), Refused>> {
        self.session
            .change_options(|options| options.evaluation = Evaluation::OnDemand);
        let done = act!(self.session, now, next, change).map(drop);
        let nodes: Vec<Id> = model.nodes.keys().copied().collect();
        let ticks = self.session.ticks();
        if let (Ok(()), Some((tick, node)), true) = (&done, place, ticks > 0) {
            let node = nodes[(node % nodes.len() as u64) as usize];
            self.session
                .demand(next, tick % ticks, [node])
                .map_err(during(DEMAND))?;
        }
        if done.is_ok() {
            self.session.settle(next).map_err(during(SETTLE))?;
        }
        self.session
            .change_options(|options| options.evaluation = Evaluation::Eager);
        Ok(done)
    }
}
fn work(bound: Bound, most: u64) -> Work {
    let all = Work::UNLIMITED;
    match bound {
        Bound::Operations => Work {
            operations: most,
            ..all
        },
        Bound::Reads => Work { reads: most, ..all },
        Bound::Cost => Work { cost: most, ..all },
        Bound::Bytes => Work { bytes: most, ..all },
    }
}
