//! The evolutions that must agree, and what is done to each besides the
//! changes of the history.
use crate::{
    learner::Learner,
    lessons::Lessons,
    model::Model,
    ops::Bytes,
    script::{Act, Attack, Step},
    sight::{capture, Sight},
};
use knotrail::{
    compute::{Archive, Budget, Evaluation, Evolution, Options, Refusal, Work},
    ordered2::{commit, Graph, Store},
    snapshot::{Id, Pin},
};
use std::{
    collections::BTreeSet,
    fmt::Debug,
    path::PathBuf,
    sync::{
        atomic::{AtomicU64, Ordering::Relaxed},
        Arc,
    },
};

const SAVED: &str = "evolution";
const UNSAVED: &str = "the archive has no evolution under the name it was saved by";
const OPEN: &str = "open its archive";
const SAVE: &str = "save itself";
const RESUME: &str = "resume from its archive";
const SETTLE: &str = "settle";
const BEGIN: &str = "begin";
const STOCK: &str = "make the first commits";
const PROBE: &str = "a probe";
const REFUSED_CALL: &str = "a call that its budget refused or that was stopped";
const OPERATIONS: usize = 1 << 20;

pub type Outcome<T> = Result<T, String>;
pub type Refused = Refusal<&'static str>;

pub fn during<E: Debug>(doing: &str) -> impl Fn(E) -> String + '_ {
    move |error| format!("failed to {doing}: {error:?}")
}
/// Make a change in an evolution or in a probe of one.
macro_rules! act {
    ($engine:expr, $store:expr, $pins:expr, $act:expr) => {
        match $act {
            Act::Observe(values) => {
                let values = values.iter().map(|(node, value)| (*node, *value));
                $engine.observe($store, values)
            }
            Act::Intervene { tick, node, value } => $engine.intervene($store, *tick, *node, *value),
            Act::Withdraw { tick, node } => $engine.withdraw($store, *tick, *node),
            Act::Reinstate { tick, node } => $engine.reinstate($store, *tick, *node),
            Act::Rebase(to) => $engine.rebase($store, $pins[*to]),
        }
    };
}
/// A store that holds the first commits and nothing that was learned.
pub fn stocked(bases: &[Model]) -> Outcome<(Store<'static>, Vec<Pin>)> {
    let mut store = Store::new();
    let mut pins = vec![];
    for base in bases {
        let edits = base.edits(None, false).map_err(during(STOCK))?;
        let prepared = commit(&store, &[], &edits).map_err(during(STOCK))?;
        pins.push(prepared.admit(&mut store).map_err(during(STOCK))?);
    }
    Ok((store, pins))
}
pub fn options(evaluation: Evaluation) -> Options {
    Options {
        operations: OPERATIONS,
        evaluation,
        ..Options::DEFAULT
    }
}
/// What was tried on the contenders.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Trials {
    pub probes: u64,
    pub refused: u64,
    pub stopped: u64,
}
pub struct Member {
    pub name: &'static str,
    pub evolution: Evolution<Learner>,
    pub store: Store<'static>,
    /// Whether it goes through probes and bounded calls first.
    pub is_attacked: bool,
    /// Where it saves itself, and how much room the archive gets.
    pub saves: Option<(PathBuf, u64)>,
    pub evaluation: Evaluation,
}
impl Member {
    pub fn new(
        name: &'static str,
        bases: &[Model],
        lessons: &Lessons,
        evaluation: Evaluation,
    ) -> Outcome<Self> {
        let (store, pins) = stocked(bases)?;
        let learner = Learner::new(lessons).map_err(during(BEGIN))?;
        let graph = Graph::open(&store, pins[0]).map_err(during(BEGIN))?;
        let evolution = Evolution::new(learner, &graph, options(evaluation));
        Ok(Self {
            name,
            evolution: evolution.map_err(during(BEGIN))?,
            store,
            is_attacked: false,
            saves: None,
            evaluation,
        })
    }
    pub fn sight(&self, ids: &BTreeSet<Id>) -> Outcome<Sight> {
        capture(&self.evolution, &self.store, ids)
    }
    fn is_as(&self, before: &Sight, ids: &BTreeSet<Id>, after: &str) -> Outcome<()> {
        match self.sight(ids)? == *before {
            true => Ok(()),
            false => Err(format!(
                "the evolution {:?} is not as it was after {after}",
                self.name
            )),
        }
    }
    /// Make a change for good. Returns what it came to and the commits that
    /// the call says it prepared.
    pub fn change(&mut self, pins: &[Pin], act: &Act) -> Outcome<Result<Vec<Pin>, Refused>> {
        let done = act!(self.evolution, &mut self.store, pins, act);
        let Ok(evolved) = done else {
            return Ok(done.map(|_| vec![]));
        };
        let mut prepared = vec![];
        for commit in &evolved.commits {
            let is_there = Graph::open(&self.store, commit.pin()).is_ok();
            if !is_there {
                let name = self.name;
                return Err(format!("{name:?} returned a commit that its store lacks"));
            }
            prepared.push(commit.pin());
        }
        Ok(Ok(prepared))
    }
    /// A step as this contender takes it: with whatever is tried first and
    /// must leave no trace.
    pub fn attempt(
        &mut self,
        pins: &[Pin],
        ids: &BTreeSet<Id>,
        step: &Step,
        trials: &mut Trials,
    ) -> Outcome<Result<Vec<Pin>, Refused>> {
        if !self.is_attacked {
            return self.change(pins, &step.act);
        }
        let before = self.sight(ids)?;
        if !step.trials.is_empty() {
            trials.probes += 1;
            let store = &mut self.store;
            self.evolution.probe(|probe| {
                for act in &step.trials {
                    let _ = act!(probe, store, pins, act);
                }
            });
            self.is_as(&before, ids, PROBE)?;
        }
        let all = Work::UNLIMITED;
        let unlimited = || Budget::UNLIMITED;
        let budget = match step.attack {
            Attack::Nothing => return self.change(pins, &step.act),
            Attack::Operations(operations) => Budget {
                logical: Work { operations, ..all },
                ..unlimited()
            },
            Attack::Reads(reads) => Budget {
                physical: Work { reads, ..all },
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
        self.evolution.change_options(|o| o.budget = budget);
        let first = self.change(pins, &step.act);
        self.evolution.change_options(|o| o.budget = unlimited());
        match first? {
            Err(Refusal::Budget(..)) => trials.refused += 1,
            Err(Refusal::Stopped) => trials.stopped += 1,
            done => return Ok(done),
        }
        self.is_as(&before, ids, REFUSED_CALL)?;
        self.change(pins, &step.act)
    }
    /// Save, forget everything, the learned commits too, and continue from
    /// the file.
    pub fn restart(&mut self, bases: &[Model], lessons: &Lessons) -> Outcome<()> {
        let Some((file, room)) = self.saves.clone() else {
            return Ok(());
        };
        let archive = Archive::open(&file, Bytes, room).map_err(during(OPEN))?;
        let saved = archive.save_evolution(SAVED, &self.evolution);
        saved.map_err(during(SAVE))?;
        drop(archive);
        // Another process would open the file anew.
        let archive = Archive::open(&file, Bytes, room).map_err(during(OPEN))?;
        let (mut store, _) = stocked(bases)?;
        let learner = Learner::new(lessons).map_err(during(RESUME))?;
        let resumed = Arc::new(archive).resume_evolution(
            SAVED,
            learner,
            &mut store,
            options(self.evaluation),
        );
        let (evolution, _) = resumed.map_err(during(RESUME))?.ok_or(UNSAVED)?;
        self.evolution = evolution;
        self.store = store;
        if self.evaluation == Evaluation::Eager {
            self.evolution.settle(&self.store).map_err(during(SETTLE))?;
        }
        Ok(())
    }
}
