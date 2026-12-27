//! Sessions that compute only what is asked for, and a model of what they
//! must leave in doubt.
//!
//! Such a session need not show a result everywhere. What it shows must be
//! right. The model says which places have no current result: everything
//! that a change can reach, until something asks for it.
use crate::{
    contender::{act, during, Arena, Outcome},
    dice::Dice,
    model::{Model, MODULUS},
    ops::{Bytes, Ops},
    plain::{Evidence, Place, Stand},
    steps::{Asked, Attack, Bound, Change, Cut, Step},
    view::{capture, short, trace_of, Differ, View},
};
use knotrail::{
    compute::{Archive, Budget, Evaluation, Options, Refusal, Session, Work},
    ordered2::Graph,
    Id, Pin,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
    sync::{
        atomic::{AtomicU64, Ordering::Relaxed},
        Arc,
    },
};

const SAVED: &str = "unasked";
const UNSAVED: &str = "the archive has no session under the name it was saved by";
const OBSERVE: &str = "observe in a probe";
const DEMAND: &str = "establish one result";
const SETTLE: &str = "settle";
const RELEASE: &str = "release results";
const SKIP: &str = "skip provenance";
const OPEN: &str = "open its archive";
const SAVE: &str = "save itself";
const RESUME: &str = "resume from its archive";
const CHANGE: &str = "make the change of the step";
const CAPACITY: u64 = 1 << 20;

/// What was done to the sessions on demand, and what they showed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    /// Places with a result that was compared, and places without one.
    pub shown: u64,
    pub hidden: u64,
    /// Changes of the evaluation while something was in doubt.
    pub switches: u64,
    /// Changes made on demand, and of those new ticks.
    pub on_demand: u64,
    pub ticks_on_demand: u64,
    pub demands: u64,
    pub probes: u64,
    /// Observations that were refused or stopped, and made again at once.
    pub refused: u64,
    pub releases: u64,
    pub restarts: u64,
    pub skips: u64,
    pub settles: u64,
    /// Calls whose count of results put in doubt was compared with the model.
    pub counted: u64,
}
impl Counts {
    fn fields(&mut self) -> [&mut u64; 13] {
        [
            &mut self.shown,
            &mut self.hidden,
            &mut self.switches,
            &mut self.on_demand,
            &mut self.ticks_on_demand,
            &mut self.demands,
            &mut self.probes,
            &mut self.refused,
            &mut self.releases,
            &mut self.restarts,
            &mut self.skips,
            &mut self.settles,
            &mut self.counted,
        ]
    }
    pub fn add(&mut self, mut other: Self) {
        for (sum, more) in self.fields().into_iter().zip(other.fields()) {
            *sum += *more;
        }
    }
    pub fn lacks_something(mut self) -> bool {
        self.fields().iter().any(|count| **count == 0)
    }
}
/// The places that a session on demand should hold no current result for.
#[derive(Clone, Debug, Default)]
pub struct Doubt {
    hidden: BTreeSet<Place>,
}
/// Who reads an occurrence, and how many ticks later.
fn readers(model: &Model, node: Id) -> impl Iterator<Item = (Id, u64)> + '_ {
    let uses = model
        .nodes
        .iter()
        .flat_map(|(id, n)| n.uses.iter().map(move |u| (*id, u)));
    uses.filter(move |(_, edge)| edge.target == node)
        .map(|(id, edge)| (id, edge.delay))
}
/// Everything that some places can affect, themselves included.
fn downstream(model: &Model, ticks: u64, seeds: BTreeSet<Place>) -> BTreeSet<Place> {
    let mut todo: Vec<Place> = seeds.iter().copied().collect();
    let mut reached = seeds;
    while let Some((tick, node)) = todo.pop() {
        for (reader, delay) in readers(model, node) {
            let place = (tick + delay, reader);
            if place.0 < ticks && reached.insert(place) {
                todo.push(place);
            }
        }
    }
    reached
}
impl Doubt {
    /// Compute a place and all that it needs and has no result for.
    fn ask(&mut self, model: &Model, evidence: &Evidence, place: Place) {
        let mut todo = vec![place];
        while let Some((tick, node)) = todo.pop() {
            if !self.hidden.remove(&(tick, node)) || evidence.replaced.contains_key(&(tick, node)) {
                continue;
            }
            let uses = model.nodes.get(&node).map_or(&[][..], |n| &n.uses);
            let read = uses
                .iter()
                .filter_map(|u| Some((tick.checked_sub(u.delay)?, u.target)));
            todo.extend(read);
        }
    }
    /// What a change puts in doubt, and how many of those places were not in
    /// doubt before. The graph and the evidence are those after the change.
    fn marks(
        &self,
        before: &Model,
        model: &Model,
        evidence: &Evidence,
        change: &Change,
    ) -> (BTreeSet<Place>, u64) {
        let ticks = evidence.ticks();
        let everywhere = |node: Id| (0..ticks).map(move |tick| (tick, node));
        let seeds: BTreeSet<Place> = match change {
            Change::Observe(_) => {
                let tick = ticks - 1;
                let is_new = |(id, node): (&Id, &crate::model::Node)| {
                    let Some(last) = tick.checked_sub(1) else {
                        return true;
                    };
                    let supplied = |at| {
                        evidence.recorded((at, *id)).is_some()
                            || evidence.replaced.contains_key(&(at, *id))
                    };
                    let reads_earlier = node.uses.iter().any(|edge| edge.delay > 0);
                    supplied(tick)
                        || supplied(last)
                        || reads_earlier
                        || self.hidden.contains(&(last, *id))
                };
                let new = model.nodes.iter().filter(|(id, node)| is_new((id, node)));
                new.map(|(id, _)| (tick, *id)).collect()
            }
            Change::Intervene { tick, node, .. }
            | Change::Withdraw { tick, node }
            | Change::Reinstate { tick, node } => BTreeSet::from([(*tick, *node)]),
            Change::Revise(_) | Change::Cycle(_) => {
                let differs =
                    |(id, node): &(&Id, &crate::model::Node)| before.nodes.get(id) != Some(node);
                let changed = model.nodes.iter().filter(differs);
                changed.flat_map(|(id, _)| everywhere(*id)).collect()
            }
        };
        let marked = downstream(model, ticks, seeds);
        // A place of a new tick was in doubt already if it was a tick ago.
        let was_hidden = |place: &Place| match change {
            Change::Observe(_) => place
                .0
                .checked_sub(1)
                .is_some_and(|last| self.hidden.contains(&(last, place.1))),
            _ => self.hidden.contains(place),
        };
        let newly = marked.iter().filter(|place| !was_hidden(place)).count() as u64;
        (marked, newly)
    }
}
/// One session that is mostly on demand.
pub struct Lazy {
    pub name: &'static str,
    session: Session<Ops>,
    options: Options,
    /// Asks to skip provenance at times. Then nothing is counted.
    skips: bool,
    doubt: Option<Doubt>,
    file: PathBuf,
    pub counts: Counts,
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
impl Lazy {
    pub fn new(name: &'static str, graph: &Graph<'_>, skips: bool, file: PathBuf) -> Outcome<Self> {
        let options = Options {
            evaluation: Evaluation::OnDemand,
            ..Options::DEFAULT
        };
        let ops = Ops { all_history: false };
        let session = Session::new(ops, graph, options.clone()).map_err(during(CHANGE))?;
        Ok(Self {
            name,
            session,
            options,
            skips,
            doubt: (!skips).then(Doubt::default),
            file,
            counts: Counts::default(),
        })
    }
    pub fn session(&self) -> &Session<Ops> {
        &self.session
    }
    fn is_eager(&self) -> bool {
        self.options.evaluation == Evaluation::Eager
    }
    fn is_in_doubt(&self, model: &Model) -> bool {
        let ticks = self.session.ticks();
        let mut places = (0..ticks).flat_map(|tick| model.nodes.keys().map(move |n| (tick, *n)));
        places.any(|(tick, node)| self.session.status(tick, node).is_none())
    }
    /// Do what a step says. The graph and evidence are those before it.
    pub fn drive(
        &mut self,
        arena: &Arena,
        before: &Model,
        evidence: &Evidence,
        (tip, next): (Pin, Pin),
        step: &Step,
    ) -> Outcome<()> {
        if matches!(step.change, Change::Cycle(_)) {
            return Ok(());
        }
        let unasked = &step.unasked;
        let (now, after) = (arena.graph(tip)?, arena.graph(next)?);
        if let Some(eager) = unasked.eager.filter(|eager| *eager != self.is_eager()) {
            self.counts.switches += u64::from(self.is_in_doubt(before));
            self.options.evaluation = match eager {
                true => Evaluation::Eager,
                false => Evaluation::OnDemand,
            };
            let evaluation = self.options.evaluation;
            self.session
                .change_options(|options| options.evaluation = evaluation);
        }
        if let Some((ticks, seed)) = unasked.probe {
            self.probe(&now, before, ticks, seed)?;
        }
        self.change(&now, &after, before, step)?;
        let mut model = before.clone();
        let mut evidence = evidence.clone();
        evidence.apply(&mut model, &step.change);
        let is_eager = self.is_eager();
        self.counts.on_demand += u64::from(!is_eager);
        let is_tick = matches!(step.change, Change::Observe(_));
        self.counts.ticks_on_demand += u64::from(!is_eager && is_tick);
        if let Some(doubt) = &mut self.doubt {
            let (marked, newly) = doubt.marks(before, &model, &evidence, &step.change);
            let counted = self.session.spent().invalidated;
            if counted != newly {
                return Err(format!(
                    "put {counted} results in doubt that were not before, where the test's model says {newly}"
                ));
            }
            self.counts.counted += 1;
            doubt.hidden.extend(marked.iter().copied());
            for place in marked.into_iter().filter(|_| is_eager) {
                doubt.ask(&model, &evidence, place);
            }
        }
        self.afterwards(arena, &after, &model, &evidence, step)
    }
    /// The change itself. An observation is first refused or stopped, if the
    /// step says so, and then made again at once.
    fn change(
        &mut self,
        now: &Graph<'_>,
        after: &Graph<'_>,
        model: &Model,
        step: &Step,
    ) -> Outcome<()> {
        let unlimited = || Budget::UNLIMITED;
        let budget = match (&step.change, step.unasked.refusal) {
            (Change::Observe(_), Attack::Logical(bound, most)) => Some(Budget {
                logical: work(bound, most),
                ..unlimited()
            }),
            (Change::Observe(_), Attack::Physical(bound, most)) => Some(Budget {
                physical: work(bound, most),
                ..unlimited()
            }),
            (Change::Observe(_), Attack::Stop(after)) => {
                let asked = AtomicU64::new(0);
                Some(Budget {
                    stop: Some(Arc::new(move || asked.fetch_add(1, Relaxed) >= after)),
                    ..unlimited()
                })
            }
            _ => None,
        };
        if let Some(budget) = budget {
            let before = capture(&self.session, model);
            self.session
                .change_options(|options| options.budget = budget);
            let first = act!(self.session, now, after, &step.change).map(drop);
            self.session
                .change_options(|options| options.budget = unlimited());
            match first {
                Err(Refusal::Budget(..) | Refusal::Stopped) => self.counts.refused += 1,
                done => return done.map_err(during(CHANGE)),
            }
            self.is_as(&before, model, "a refused or stopped observation")?;
        }
        let done = act!(self.session, now, after, &step.change);
        done.map(drop).map_err(during(CHANGE))
    }
    fn is_as(&self, before: &View, model: &Model, after: &str) -> Outcome<()> {
        match trace_of(before, &capture(&self.session, model)) {
            Some(trace) => Err(format!("is not as it was: {after} left a trace at {trace}")),
            None => Ok(()),
        }
    }
    /// A probe that adds ticks and asks for something in them.
    fn probe(&mut self, now: &Graph<'_>, model: &Model, ticks: u64, seed: u64) -> Outcome<()> {
        let before = capture(&self.session, model);
        let nodes: Vec<Id> = model.nodes.keys().copied().collect();
        let mut dice = Dice::new(seed);
        let tried = self.session.probe(|probe| {
            for _ in 0..ticks {
                let node = dice.pick(&nodes).unwrap_or(1);
                let values = [(node, dice.below(MODULUS))];
                probe.observe(now, values).map_err(during(OBSERVE))?;
                // Mostly in the tick just added.
                let back = if dice.chance(3) {
                    dice.below(probe.ticks())
                } else {
                    0
                };
                let (tick, node) = (probe.ticks() - 1 - back, dice.pick(&nodes).unwrap_or(1));
                probe.demand(now, tick, [node]).map_err(during(DEMAND))?;
            }
            Ok::<(), String>(())
        });
        tried?;
        self.counts.probes += 1;
        self.is_as(&before, model, "a probe that added ticks")
    }
    /// What follows the change: single demands, a release, a restart, a
    /// question about provenance, a settle. The graph is the one after it.
    fn afterwards(
        &mut self,
        arena: &Arena,
        graph: &Graph<'_>,
        model: &Model,
        evidence: &Evidence,
        step: &Step,
    ) -> Outcome<()> {
        let unasked = &step.unasked;
        let ticks = evidence.ticks();
        let nodes: Vec<Id> = model.nodes.keys().copied().collect();
        let everything = || (0..ticks).flat_map(|tick| nodes.iter().map(move |n| (tick, *n)));
        for (asked, node) in unasked.demands.iter().filter(|_| ticks > 0) {
            let node = nodes[(node % nodes.len() as u64) as usize];
            let tick = match asked {
                Asked::Last => ticks - 1,
                Asked::Earlier(back) => back % ticks,
            };
            self.session
                .demand(graph, tick, [node])
                .map_err(during(DEMAND))?;
            self.counts.demands += 1;
            if let Some(doubt) = &mut self.doubt {
                doubt.ask(model, evidence, (tick, node));
            }
        }
        if let Some(cut) = unasked.release {
            let before = match cut {
                Cut::All => ticks,
                Cut::OneLess => ticks.saturating_sub(1),
                Cut::Zero => 0,
            };
            self.session
                .release(graph, before)
                .map_err(during(RELEASE))?;
            self.counts.releases += 1;
            if let Some(doubt) = &mut self.doubt {
                doubt
                    .hidden
                    .extend(everything().filter(|place| place.0 < before));
            }
        }
        if unasked.restart {
            let archive = Archive::open(&self.file, Bytes, CAPACITY).map_err(during(OPEN))?;
            archive.save(SAVED, &self.session).map_err(during(SAVE))?;
            let archive = Arc::new(archive);
            let ops = Ops { all_history: false };
            let resumed = archive.resume(SAVED, ops, &arena.store, self.options.clone());
            self.session = resumed.map_err(during(RESUME))?.ok_or(UNSAVED)?;
            self.counts.restarts += 1;
            if let Some(doubt) = &mut self.doubt {
                doubt.hidden = everything().collect();
            }
        }
        let settles = unasked.settle || (self.skips && unasked.skip == Some(true));
        if settles {
            self.session.settle(graph).map_err(during(SETTLE))?;
            self.counts.settles += 1;
            if let Some(doubt) = &mut self.doubt {
                doubt.hidden.clear();
            }
        }
        if let (true, Some(_)) = (self.skips, unasked.skip) {
            self.session.skip_provenance(graph).map_err(during(SKIP))?;
            self.counts.skips += 1;
        }
        Ok(())
    }
    /// Where the session shows something that is not right, or shows or hides
    /// another place than the model says.
    pub fn differences(
        &mut self,
        cold: &View,
        plain: &BTreeMap<Place, Stand>,
        model: &Model,
    ) -> Vec<Differ> {
        let view = capture(&self.session, model);
        let name = self.name;
        let mut found = vec![];
        let mut differ = |place: Option<Place>, what: String| {
            found.push(Differ {
                tick: place.map(|place| place.0),
                node: place.map(|place| place.1),
                what,
            })
        };
        if (view.ticks, view.revision) != (cold.ticks, cold.revision) {
            let (ours, theirs) = (
                (cold.ticks, short(&cold.revision)),
                (view.ticks, short(&view.revision)),
            );
            differ(
                None,
                format!("ticks and revision: cold has {ours:?}, {name} has {theirs:?}"),
            );
        }
        for (place, held) in &view.held {
            let truth = cold.held.get(place);
            let Some(stand) = &held.stand else {
                self.counts.hidden += 1;
                continue;
            };
            self.counts.shown += 1;
            let right = plain.get(place);
            if right != Some(stand) {
                differ(
                    Some(*place),
                    format!("a result is shown that should be in doubt: plain has {right:?}, {name} shows {stand:?}"),
                );
            }
            let cause = truth.and_then(|truth| truth.cause);
            if cause != held.cause {
                let (ours, theirs) = (cause.as_ref().map(short), held.cause.as_ref().map(short));
                differ(
                    Some(*place),
                    format!("the cause of a result that is shown: cold has {ours:?}, {name} has {theirs:?}"),
                );
            }
            let provenance = truth.and_then(|truth| truth.provenance);
            if held.provenance.is_some() && provenance != held.provenance {
                let (ours, theirs) = (
                    provenance.as_ref().map(short),
                    held.provenance.as_ref().map(short),
                );
                differ(
                    Some(*place),
                    format!("the provenance of a result that is shown: cold has {ours:?}, {name} has {theirs:?}"),
                );
            }
        }
        if let Some(doubt) = &self.doubt {
            for (place, held) in &view.held {
                let (shown, expected) = (held.stand.is_some(), !doubt.hidden.contains(place));
                if shown != expected {
                    differ(
                        Some(*place),
                        format!("what is in doubt: the test's model says shown {expected}, {name} shows a result {shown}"),
                    );
                }
            }
        }
        found
    }
    /// Compute everything, for the comparison at the end of a history.
    pub fn settle(&mut self, graph: &Graph<'_>) -> Outcome<&mut Session<Ops>> {
        self.session.settle(graph).map_err(during(SETTLE))?;
        Ok(&mut self.session)
    }
}
