//! Resolves one operation against results that are already known.
use super::{
    budget::Work,
    cause::{Cause, Source},
    evidence::Evidence,
    memo::{Memo, Recall},
    meter::Meter,
    revisions::Graphs,
    timeline::{Held, Kept, Timeline},
    topics::{Found, Topics},
    Call, Dependence, Input, Operations, Outcome, Place, Read, Refusal, Schedule, Wait,
};
use crate::{
    ordered2::{Lookups, Maps, Occurrence, Outgoing},
    snapshot::{Error, Pin},
};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
    time::{Duration, Instant},
};

/// Everything a pass reads. Nothing here changes while it runs.
pub(super) struct Context<'p, 'g, O: Operations> {
    pub ops: &'p O,
    pub graphs: &'p Graphs<'p, 'g>,
    pub evidence: &'p Evidence<O::Value>,
    pub results: &'p Timeline<O::Value>,
    pub stale: &'p super::stale::Stale,
    pub topics: &'p Topics,
    pub memo: &'p Memo<O::Value>,
    pub archive: Option<&'p dyn Recall<O::Value>>,
    pub meter: &'p Meter,
    /// Whether places with the same cause may share one result.
    pub shares: bool,
    pub schedule: Schedule,
}
/// Results established by the current pass.
pub(super) type Fresh<V> = BTreeMap<Place, Box<Done<V>>>;
#[derive(Debug)]
pub(super) struct Done<V> {
    pub kept: Kept<V>,
    pub provenance: Pin,
    /// Applied to the cause.
    pub outcome: fn(Pin) -> Outcome,
    /// Time spent in the consumer's operation, if it ran.
    pub took: Option<Duration>,
    /// What the result takes logically, except its size.
    pub work: Work,
}
impl<V> Clone for Done<V> {
    fn clone(&self) -> Self {
        Self {
            kept: self.kept.clone(),
            ..*self
        }
    }
}
/// How far one operation got.
pub(super) enum Step<'k, V> {
    Done(Box<Done<V>>),
    /// These results are needed first.
    Needs(Box<[Place]>),
    /// Everything is known except the result.
    Ready(Box<Ready<'k, V>>),
}
/// An operation with its complete inputs.
pub(super) struct Ready<'k, V> {
    pub cause: Pin,
    pub provenance: Pin,
    meter: &'k Meter,
    place: Place,
    node: Occurrence<'k>,
    pub inputs: Vec<Input<'k, V>>,
    observed: Option<&'k V>,
    found: Found<'k>,
    /// Uses that keep it from running.
    waits: Vec<Wait>,
}
impl<'k, V> Ready<'k, V> {
    fn call(&self) -> Call<'_, V> {
        Call {
            node: self.node,
            inputs: &self.inputs,
            observed: self.observed,
            found: &self.found,
            meter: self.meter,
        }
    }
    /// Uses, and occurrences found under topics.
    fn reads(&self) -> usize {
        self.inputs.len() + self.found.values().map(Vec::len).sum::<usize>()
    }
}
/// A ready operation after asking whether it has to run.
pub(super) enum Prepared<V> {
    Done(Box<Done<V>>),
    /// It must, and this is what it takes.
    Run(Work),
}
impl<V> Prepared<V> {
    pub fn work(&self) -> Work {
        match self {
            Self::Done(done) => done.work,
            Self::Run(work) => *work,
        }
    }
}
/// Where one use gets its input.
enum Link<'k, V> {
    Kept {
        kept: &'k Kept<V>,
        provenance: Pin,
        dependence: Dependence,
    },
    BeforeStart,
    Blocked,
}
impl<'k, V> Link<'k, V> {
    fn read(&self) -> Read<'k, V> {
        match self {
            Self::Kept { kept, .. } => kept.value().map_or(Read::Pending, Read::Value),
            Self::BeforeStart => Read::BeforeStart,
            Self::Blocked => Read::Blocked,
        }
    }
    /// What the reader is told about the past of its input.
    fn history(&self) -> Option<Pin> {
        match self {
            Self::Kept {
                provenance,
                dependence: Dependence::History,
                ..
            } => Some(*provenance),
            _ => None,
        }
    }
    fn is_value_only(&self) -> bool {
        let of = |dependence: &Dependence| *dependence == Dependence::Value;
        matches!(self, Self::Kept { dependence, .. } if of(dependence))
    }
    /// What the reader depends on.
    fn declared(&self) -> Source {
        match self {
            Self::Kept { kept, .. } if self.is_value_only() => match &kept.held {
                Held::Value { identity, .. } => Source::Identity(*identity),
                Held::Pending(_) => Source::Pending,
            },
            _ => self.complete(),
        }
    }
    /// Where the input came from, whatever the reader depends on.
    fn complete(&self) -> Source {
        match self {
            Self::Kept { provenance, .. } => Source::Provenance(*provenance),
            Self::BeforeStart => Source::BeforeStart,
            Self::Blocked => Source::Blocked,
        }
    }
}
/// Uses whose input is pending although the operation needs it.
fn awaited<O: Operations>(
    ops: &O,
    uses: &[Outgoing<'_>],
    links: &[Link<'_, O::Value>],
) -> Vec<Wait> {
    let is_pending =
        |link: &Link<'_, _>| matches!(link, Link::Kept { kept, .. } if kept.value().is_none());
    let pairs = uses.iter().zip(links);
    let waiting = pairs.filter(|(edge, link)| is_pending(link) && !ops.accepts_pending(edge));
    waiting.map(|(edge, _)| Wait::Use(edge.id)).collect()
}
type Resolved<'k, O> =
    Result<Step<'k, <O as Operations>::Value>, Refusal<<O as Operations>::Error>>;
pub(super) type Established<O> =
    Result<Box<Done<<O as Operations>::Value>>, Refusal<<O as Operations>::Error>>;
pub(super) type Asked<O> =
    Result<Prepared<<O as Operations>::Value>, Refusal<<O as Operations>::Error>>;

impl<'p, 'g, O: Operations> Context<'p, 'g, O> {
    /// A result that holds, with its provenance.
    fn known<'k>(
        &'k self,
        fresh: &'k Fresh<O::Value>,
        place: Place,
    ) -> Option<(&'k Kept<O::Value>, Pin)> {
        if let Some(done) = fresh.get(&place) {
            return Some((&done.kept, done.provenance));
        }
        if self.stale.contains(place) {
            return None;
        }
        let origin = self.results.origin(place)?;
        Some((self.results.find(&origin.cause)?, origin.provenance))
    }
    /// Link the chosen uses, or list the results they still need.
    fn link<'k>(
        &'k self,
        fresh: &'k Fresh<O::Value>,
        tick: u64,
        uses: &[Outgoing<'_>],
        links: &mut [Link<'k, O::Value>],
        is_chosen: impl Fn(&Outgoing<'_>) -> bool,
    ) -> Result<BTreeSet<Place>, Error> {
        let mut missing = BTreeSet::new();
        for (edge, link) in uses.iter().zip(links) {
            if !is_chosen(edge) {
                continue;
            }
            let Some(at) = tick.checked_sub(self.ops.delay(edge)) else {
                *link = Link::BeforeStart;
                continue;
            };
            // The target may be newer than the tick this reads.
            let graph = self.graphs.at(at)?;
            if at < tick && !graph.has_node(edge.target)? {
                *link = Link::BeforeStart;
                continue;
            }
            match self.known(fresh, (at, edge.target)) {
                Some((kept, provenance)) => {
                    let target = graph.node(edge.target)?;
                    *link = Link::Kept {
                        kept,
                        provenance,
                        dependence: self.ops.dependence(edge, &target),
                    };
                }
                None => _ = missing.insert((at, edge.target)),
            }
        }
        Ok(missing)
    }
    /// Places for which this is the same establish one result together.
    pub fn share(&self, ready: &Ready<'_, O::Value>) -> (Pin, Option<Place>) {
        (ready.cause, (!self.shares).then_some(ready.place))
    }
    /// Find a result that can be reused, or everything needed to establish it.
    pub fn resolve<'k>(&'k self, fresh: &'k Fresh<O::Value>, place: Place) -> Resolved<'k, O> {
        let ready = match self.look(fresh, place)? {
            Step::Ready(ready) => ready,
            step => return Ok(step),
        };
        let (cause, provenance) = (ready.cause, ready.provenance);
        // Reuse is charged like a run, so the cost is asked for as well.
        let reuse = |kept: &Kept<O::Value>, outcome| {
            let cost = kept.value().map_or(0, |_| self.ops.cost(&ready.call()));
            let work = one(ready.reads(), cost);
            Ok(done(kept.clone(), provenance, outcome, work))
        };
        if let Some(kept) = self.results.at(place).filter(|k| k.cause == cause) {
            let before = self.results.origin(place).map(|o| o.provenance);
            return match before == Some(provenance) {
                true => reuse(kept, Outcome::SameCause),
                false => reuse(kept, Outcome::NewProvenance),
            };
        }
        if let Some(kept) = self.results.find(&cause).or_else(|| self.memo.get(&cause)) {
            return reuse(kept, Outcome::Remembered);
        }
        if !ready.waits.is_empty() {
            return Ok(Step::Done(suspended(&ready, ready.waits.clone())));
        }
        Ok(Step::Ready(ready))
    }
    /// Find the inputs and the cause of a result, or what is still missing.
    /// Only a replaced result is done at once.
    pub fn look<'k>(&'k self, fresh: &'k Fresh<O::Value>, place: Place) -> Resolved<'k, O> {
        let meter = self.meter;
        meter.proceed()?;
        let (tick, id) = place;
        let graph = self.graphs.at(tick)?;
        let node = graph.node(id)?;
        if let Some(value) = self.evidence.replacement(place) {
            let identity = self.ops.identity(value);
            let cause = Cause::operation(&self.ops.version(), &node);
            let kept = Kept {
                cause: cause.replaced(&identity),
                held: Held::Value {
                    identity,
                    value: value.clone(),
                },
            };
            let provenance = kept.cause;
            return Ok(done(kept, provenance, Outcome::Replaced, one(0, 0)));
        }
        let refuse = |error| Refusal::Operation {
            node: id,
            tick,
            error,
        };
        let row = graph.complete_row(id)?;
        let uses = row.uses();
        meter.read(uses.len())?;
        let observed = self.evidence.observation(place);
        let mut links: Vec<_> = uses.iter().map(|_| Link::Blocked).collect();

        let is_candidate = |edge: &Outgoing<'_>| self.ops.is_candidate(edge);
        let missing = self.link(fresh, tick, uses, &mut links, |e| !is_candidate(e))?;
        if !missing.is_empty() {
            return Ok(Step::Needs(missing.into_iter().collect()));
        }
        let found = self.find(&graph, place)?;
        let mut waits = awaited(self.ops, uses, &links);
        if waits.is_empty() && uses.iter().any(is_candidate) {
            let inputs = inputs(uses, &links);
            let call = Call {
                node,
                inputs: &inputs,
                observed: observed.map(|v| &**v),
                found: &found,
                meter,
            };
            let chosen: BTreeSet<_> = self
                .ops
                .select(&call)
                .map_err(refuse)?
                .into_iter()
                .collect();
            let is_chosen = |e: &Outgoing<'_>| is_candidate(e) && chosen.contains(&e.id);
            if uses.iter().filter(|e| is_chosen(e)).count() != chosen.len() {
                return Err(Error::Invalid.into());
            }
            meter.read(chosen.len())?;
            let missing = self.link(fresh, tick, uses, &mut links, is_chosen)?;
            if !missing.is_empty() {
                return Ok(Step::Needs(missing.into_iter().collect()));
            }
            waits = awaited(self.ops, uses, &links);
        }
        let digest = |source: fn(&Link<'k, O::Value>) -> Source| {
            let mut cause = Cause::operation(&self.ops.version(), &node);
            for (edge, link) in uses.iter().zip(&links) {
                cause.input(edge, &source(link))?;
            }
            if let Some(value) = observed {
                cause.observed(&self.ops.identity(value));
            }
            for (topic, nodes) in &found {
                cause.found(topic, nodes);
            }
            Ok::<_, Error>(cause.finish())
        };
        let cause = digest(Link::declared)?;
        // Without a use that depends on a value alone they are the same.
        let provenance = match links.iter().any(Link::is_value_only) {
            true => digest(Link::complete)?,
            false => cause,
        };
        let ready = Box::new(Ready {
            cause,
            provenance,
            meter,
            place,
            node,
            inputs: inputs(uses, &links),
            observed: observed.map(|v| &**v),
            found,
            waits,
        });
        Ok(Step::Ready(ready))
    }
    /// What there is under the topics that an operation watches.
    fn find(&self, graph: &Lookups<'g>, (tick, id): Place) -> Result<Found<'g>, Refusal<O::Error>> {
        let mut found = Found::new();
        for topic in self.topics.watched_by(id, tick) {
            let mut ids = vec![];
            for id in self.topics.under(topic, tick) {
                self.meter.read(1)?;
                ids.push(id);
            }
            ids.sort_unstable();
            let nodes = ids.into_iter().map(|id| graph.node(id));
            found.insert(topic, nodes.collect::<Result<_, _>>()?);
        }
        Ok(found)
    }
    /// Read the result from the archive, or find out whether the operation
    /// waits and what it costs to run.
    pub fn prepare(&self, ready: &Ready<'_, O::Value>) -> Asked<O> {
        ready.meter.proceed()?;
        let reads = ready.reads();
        let archived = self.archive.and_then(|a| a.recall(&ready.cause));
        // A changed decoder must not pass off another value under this cause.
        let is_true = |kept: &Kept<O::Value>| match &kept.held {
            Held::Value { identity, value } => self.ops.identity(value) == *identity,
            Held::Pending(_) => false,
        };
        if let Some(kept) = archived.filter(is_true) {
            return Ok(Prepared::Done(Box::new(Done {
                kept,
                provenance: ready.provenance,
                outcome: Outcome::Recalled,
                took: None,
                work: one(reads, self.ops.cost(&ready.call())),
            })));
        }
        let call = ready.call();
        let waits = self.ops.waits(&call);
        if !waits.is_empty() {
            let is_own = |wait: &Wait| match wait {
                Wait::Use(id) => call.inputs.iter().any(|input| input.edge.id == *id),
                Wait::Topic(topic) => call.found(topic).is_some(),
                Wait::Observation | Wait::Declaration => true,
            };
            return match waits.iter().all(is_own) {
                true => Ok(Prepared::Done(suspended(ready, waits))),
                false => Err(Error::Invalid.into()),
            };
        }
        Ok(Prepared::Run(one(reads, self.ops.cost(&call))))
    }
    /// Run an operation that has to.
    pub fn run(&self, ready: &Ready<'_, O::Value>, work: Work) -> Established<O> {
        ready.meter.proceed()?;
        let (tick, node) = ready.place;
        let refuse = |error| Refusal::Operation { node, tick, error };
        let start = Instant::now();
        let value = self.ops.run(ready.call()).map_err(refuse)?;
        let took = Some(start.elapsed());
        let kept = Kept {
            cause: ready.cause,
            held: Held::Value {
                identity: self.ops.identity(&value),
                value: Arc::new(value),
            },
        };
        Ok(Box::new(Done {
            kept,
            provenance: ready.provenance,
            outcome: Outcome::Ran,
            took,
            work,
        }))
    }
}
/// The work of one operation.
fn one(reads: usize, cost: u64) -> Work {
    Work {
        operations: 1,
        reads: reads as u64,
        cost,
        ..Work::default()
    }
}
fn suspended<V>(ready: &Ready<'_, V>, waits: Vec<Wait>) -> Box<Done<V>> {
    let (cause, held) = (ready.cause, Held::Pending(waits.into()));
    Box::new(Done {
        kept: Kept { cause, held },
        provenance: ready.provenance,
        outcome: Outcome::Suspended,
        took: None,
        work: one(ready.reads(), 0),
    })
}
fn done<'k, V>(
    kept: Kept<V>,
    provenance: Pin,
    outcome: fn(Pin) -> Outcome,
    work: Work,
) -> Step<'k, V> {
    Step::Done(Box::new(Done {
        kept,
        provenance,
        outcome,
        took: None,
        work,
    }))
}
fn inputs<'c, V>(uses: &[Outgoing<'c>], links: &[Link<'c, V>]) -> Vec<Input<'c, V>> {
    let pair = |(edge, link): (&Outgoing<'c>, &Link<'c, V>)| Input {
        edge: *edge,
        read: link.read(),
        history: link.history(),
    };
    uses.iter().zip(links).map(pair).collect()
}
