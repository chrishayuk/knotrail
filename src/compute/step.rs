//! Resolves one operation against results that are already known.
use super::{
    budget::Work,
    cause::{Cause, Method, Source},
    evidence::{Evidence, Supplied},
    lost::{Lost, Ran},
    memo::{Lent, Memo},
    meter::Meter,
    order::Order,
    revisions::{Graphs, Opened},
    rows::Known,
    stale::Stale,
    timeline::{Held, Identity, Kept, Placed, Timeline},
    topics::{Found, Topics},
    unread::{Seen, Slots},
    window::Choice,
    Call, Dependence, Input, Operations, Outcome, Place, Read, Refusal, Schedule, Wait,
};
use crate::{
    ordered2::{Maps, Occurrence, Outgoing},
    Error, Id, Pin,
};
use std::{
    cell::OnceCell,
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
    pub stale: &'p Stale,
    /// What is restored and not computed for the call.
    pub lost: Option<&'p Lost>,
    /// See [`super::state::State::replaced`].
    pub replaced: Option<&'p Fresh<O::Value>>,
    pub ran: &'p Ran,
    /// Whether this only takes in results beforehand. Then what may never have run does not
    /// run now either.
    pub is_ahead: bool,
    pub topics: &'p Topics,
    pub memo: &'p Memo<O::Value>,
    pub saved: Option<Lent<'p, O::Value>>,
    pub meter: &'p Meter,
    /// Whether places with the same cause may share one result.
    pub shares: bool,
    pub schedule: Schedule,
    pub traces: Traces<'p>,
}
/// Which occurrences to work out provenance for. For others it is the same as
/// the cause, and nobody may look at it.
#[derive(Clone, Copy)]
pub(super) enum Traces<'p> {
    All,
    Heard(&'p Order),
}
impl Traces<'_> {
    pub fn covers(&self, id: Id) -> bool {
        match self {
            Self::All => true,
            Self::Heard(order) => order.is_heard(id),
        }
    }
}
/// No results at all, for a [`Context`] to refer to.
pub(super) struct Nothing<V> {
    results: Timeline<V>,
    stale: Stale,
    memo: Memo<V>,
}
impl<V> Default for Nothing<V> {
    fn default() -> Self {
        Self {
            results: Timeline::default(),
            stale: Stale::default(),
            memo: Memo::new(0),
        }
    }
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
    /// See [`Ready::read`].
    pub read: Vec<Place>,
}
impl<V> Done<V> {
    /// One that nobody has to establish.
    pub fn known(placed: Placed<V>) -> Self {
        Self {
            kept: placed.kept,
            provenance: placed.provenance,
            outcome: Outcome::SameCause,
            took: None,
            work: Work::default(),
            read: vec![],
        }
    }
}
impl<V> Clone for Done<V> {
    fn clone(&self) -> Self {
        Self {
            kept: self.kept.clone(),
            read: self.read.clone(),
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
    /// Which inputs this pass had to establish. Listed only if something is lost.
    pub read: Vec<Place>,
    observed: Option<Supplied<V>>,
    /// The identity of what was observed.
    witness: Option<Pin>,
    found: Found<'k>,
    /// Uses that keep it from running.
    waits: Vec<Wait>,
    /// Inputs that the operation looked at to select others.
    consulted: Slots,
}
impl<'k, V> Ready<'k, V> {
    fn call(&self) -> Call<'_, V> {
        Call {
            node: self.node,
            inputs: &self.inputs,
            observed: self.observed.as_deref(),
            found: &self.found,
            meter: self.meter,
        }
    }
    /// Identify the operation with everything it may read, given what each of
    /// its inputs contributes.
    pub fn digest(
        &self,
        method: &Method,
        sources: impl IntoIterator<Item = Source>,
    ) -> Result<Pin, Error> {
        let mut cause = Cause::operation(method, &self.node);
        for (input, source) in self.inputs.iter().zip(sources) {
            cause.input(&input.edge, &source);
        }
        if let Some(witness) = &self.witness {
            cause.observed(witness);
        }
        for (topic, nodes) in &self.found {
            cause.found(topic, nodes);
        }
        Ok(cause.finish())
    }
    pub fn is_observed(&self) -> bool {
        self.observed.is_some()
    }
    pub fn is_consulted(&self, slot: usize) -> bool {
        self.consulted.contains(slot)
    }
    pub fn found(&self) -> &Found<'k> {
        &self.found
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
    fn is_value_only(&self) -> bool {
        let of = |dependence: &Dependence| *dependence == Dependence::Value;
        matches!(self, Self::Kept { dependence, .. } if of(dependence))
    }
    /// What the reader depends on. Only a reader of the value alone needs its identity.
    fn declared<O: Operations<Value = V>>(&self, ops: &O) -> Source {
        match self {
            Self::Kept { kept, .. } if self.is_value_only() => {
                kept.identity(ops).map_or(Source::Pending, Source::Identity)
            }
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
/// The graph of a tick, opened again only if the last one was another.
fn last_at<'l, 'r, 'g>(
    last: &'l mut Option<(u64, Opened<'r, 'g>)>,
    graphs: &'r Graphs<'_, 'g>,
    at: u64,
) -> Result<&'l Opened<'r, 'g>, Error> {
    let opened = match last.take_if(|(tick, _)| *tick == at) {
        Some(opened) => opened,
        None => (at, graphs.at(at)?),
    };
    Ok(&last.insert(opened).1)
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
    /// The same evidence and graphs, but nothing to reuse or share.
    pub fn without_results<'a>(&'a self, nothing: &'a Nothing<O::Value>) -> Context<'a, 'g, O> {
        Context {
            results: &nothing.results,
            stale: &nothing.stale,
            lost: None,
            replaced: None,
            memo: &nothing.memo,
            saved: None,
            shares: false,
            ..*self
        }
    }
    /// Whether anything is lost at all.
    pub fn has_lost(&self) -> bool {
        self.lost.is_some_and(|lost| !lost.is_empty())
    }
    /// See [`Lost::is_free`].
    pub fn is_free(&self, place: Place) -> bool {
        self.lost.is_some_and(|lost| lost.is_free(place))
    }
    /// The same for taking in results beforehand.
    pub fn ahead(&self) -> Context<'_, 'g, O> {
        Context {
            is_ahead: true,
            ..*self
        }
    }
    /// Whether establishing this runs no operation that may never have run there.
    pub fn has_run(&self, place: Place) -> bool {
        let is_supplied = || self.evidence.replacement(place).is_some();
        self.is_free(place) || self.ran.contains(place) || is_supplied()
    }
    /// A result that holds, with its provenance.
    fn known<'k>(
        &'k self,
        fresh: &'k Fresh<O::Value>,
        place: Place,
    ) -> Option<(&'k Kept<O::Value>, Pin)> {
        let replaced = || self.replaced.and_then(|replaced| replaced.get(&place));
        if let Some(done) = fresh.get(&place).or_else(replaced) {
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
        (uses, row): (&[Outgoing<'_>], Option<&Known>),
        links: &mut [Link<'k, O::Value>],
        read: &mut Vec<Place>,
        is_chosen: impl Fn(&Outgoing<'_>) -> bool,
    ) -> Result<BTreeSet<Place>, Error> {
        let mut missing = BTreeSet::new();
        let here = self.graphs.revisions.at(tick).ok_or(Error::Missing)?;
        // Most uses read the same tick as the one before them.
        let mut last: Option<(u64, Opened<'_, 'g>)> = None;
        for (slot, (edge, link)) in uses.iter().zip(links).enumerate() {
            if !is_chosen(edge) {
                continue;
            }
            // What the consumer said before, or else is asked now.
            let said = row.and_then(|row| row.said(slot));
            let delay = said.map_or_else(|| self.ops.delay(edge), |said| said.delay);
            let Some(at) = tick.checked_sub(delay) else {
                *link = Link::BeforeStart;
                continue;
            };
            // The target may be newer than the tick this reads.
            if at < tick && !last_at(&mut last, self.graphs, at)?.has_node(edge.target)? {
                *link = Link::BeforeStart;
                continue;
            }
            match self.known(fresh, (at, edge.target)) {
                Some((kept, provenance)) => {
                    if self.has_lost() && fresh.contains_key(&(at, edge.target)) {
                        read.push((at, edge.target));
                    }
                    // The target may have been declared otherwise at that tick.
                    let is_here = || at == tick || self.graphs.revisions.at(at) == Some(here);
                    let dependence = match said {
                        Some(said) if is_here() => said.dependence,
                        _ => {
                            let graph = last_at(&mut last, self.graphs, at)?;
                            self.ops.dependence(edge, &graph.node(edge.target)?)
                        }
                    };
                    *link = Link::Kept {
                        kept,
                        provenance,
                        dependence,
                    };
                }
                None => _ = missing.insert((at, edge.target)),
            }
        }
        Ok(missing)
    }
    /// What an operation is certain to read and what is not known yet. What it selects
    /// depends on values, so what it could select comes second, as far as that is foreseen.
    pub fn lacks(
        &self,
        fresh: &Fresh<O::Value>,
        (tick, id): Place,
        foresees: Choice,
    ) -> Result<[BTreeSet<Place>; 2], Refusal<O::Error>> {
        self.meter.proceed()?;
        self.meter.reaches(tick)?;
        if self.evidence.replacement((tick, id)).is_some() {
            return Ok(Default::default());
        }
        let graph = self.graphs.at(tick)?;
        let row = self.graphs.kept(tick, id);
        let uses = match row.and_then(Known::uses) {
            Some(uses) => uses.collect(),
            None => graph.complete_row(id)?.into_uses(),
        };
        self.meter.read(uses.len())?;
        let mut links: Vec<_> = uses.iter().map(|_| Link::Blocked).collect();
        let is_candidate = |edge: &Outgoing<'_>| self.ops.is_candidate(edge);
        let uses = (&uses[..], row);
        let mut link = |are_candidates: bool| {
            let is_asked = |edge: &Outgoing<'_>| is_candidate(edge) == are_candidates;
            self.link(fresh, tick, uses, &mut links, &mut vec![], is_asked)
        };
        let certain = link(false)?;
        let mut possible = BTreeSet::new();
        match foresees {
            Choice::Unseen | Choice::AsNeeded => {}
            Choice::Lost => {
                possible = link(true)?;
                possible.retain(|place| self.is_free(*place));
            }
            Choice::All => {
                possible = link(true)?;
                possible.retain(|place| self.has_run(*place));
            }
        }
        Ok([certain, possible])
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
            let read = ready.read.clone();
            Ok(done(kept.clone(), provenance, outcome, work, read))
        };
        let origin = self.results.origin(place);
        let before = origin.and_then(|origin| self.results.find(&origin.cause));
        if let Some(kept) = before.filter(|kept| kept.cause == cause) {
            let is_same = origin.is_some_and(|origin| origin.provenance == provenance);
            return match !self.traces.covers(place.1) || is_same {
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
        if let Some((kept, seen)) = before.and_then(|kept| Some((kept, kept.seen.as_ref()?))) {
            if seen.is_same(&Method::of(self.ops, &ready.node), &ready)? {
                let kept = Kept {
                    cause,
                    ..kept.clone()
                };
                return reuse(&kept, Outcome::Unread);
            }
        }
        Ok(Step::Ready(ready))
    }
    /// Find the inputs and the cause of a result, or what is still missing.
    /// Only a replaced result is done at once.
    pub fn look<'k>(&'k self, fresh: &'k Fresh<O::Value>, place: Place) -> Resolved<'k, O> {
        let meter = self.meter;
        meter.proceed()?;
        let (tick, id) = place;
        meter.reaches(tick)?;
        // Opened only if something is not known already.
        let graph = OnceCell::new();
        let open = || match graph.get() {
            Some(graph) => Ok(graph),
            None => {
                let opened = self.graphs.at(tick)?;
                Ok::<&Opened<'_, 'g>, Error>(graph.get_or_init(|| opened))
            }
        };
        // Whoever shares nothing checks what is known, so it looks for itself.
        let row = self.graphs.kept(tick, id).filter(|_| self.shares);
        let node = row.map_or_else(|| open()?.node(id), |row| Ok(row.node()))?;
        if let Some(value) = self.evidence.replacement(place) {
            let identity = self.ops.identity(value);
            let cause = Cause::operation(&Method::of(self.ops, &node), &node);
            let kept = Kept {
                cause: cause.replaced(&identity),
                held: Held::Value {
                    identity: Identity::known(identity),
                    value: value.clone(),
                },
                seen: None,
            };
            let provenance = kept.cause;
            return Ok(done(kept, provenance, Outcome::Replaced, one(0, 0), vec![]));
        }
        let refuse = |error| Refusal::Operation {
            node: id,
            tick,
            error,
        };
        let uses = match row.and_then(Known::uses) {
            Some(uses) => uses.collect(),
            None => open()?.complete_row(id)?.into_uses(),
        };
        let uses = &uses[..];
        meter.read(uses.len())?;
        let observed = self.evidence.observation(place)?;
        let mut links: Vec<_> = uses.iter().map(|_| Link::Blocked).collect();
        let mut read = vec![];

        let is_candidate = |edge: &Outgoing<'_>| self.ops.is_candidate(edge);
        let missing = self.link(fresh, tick, (uses, row), &mut links, &mut read, |e| {
            !is_candidate(e)
        })?;
        if !missing.is_empty() {
            return Ok(Step::Needs(missing.into_iter().collect()));
        }
        let found = self.find(open, place)?;
        let mut waits = awaited(self.ops, uses, &links);
        let mut consulted = Slots::default();
        if waits.is_empty() && uses.iter().any(is_candidate) {
            let inputs = inputs(self.ops, uses, &links);
            let call = Call {
                node,
                inputs: &inputs,
                observed: observed.as_deref(),
                found: &found,
                meter,
            };
            let chosen: BTreeSet<_> = self
                .ops
                .select(&call)
                .map_err(refuse)?
                .into_iter()
                .collect();
            consulted = Slots::of(&inputs, |input| input.is_read());
            let is_chosen = |e: &Outgoing<'_>| is_candidate(e) && chosen.contains(&e.id);
            if uses.iter().filter(|e| is_chosen(e)).count() != chosen.len() {
                return Err(Refusal::Foreign { node: id, tick });
            }
            meter.read(chosen.len())?;
            let missing = self.link(fresh, tick, (uses, row), &mut links, &mut read, is_chosen)?;
            if !missing.is_empty() {
                return Ok(Step::Needs(missing.into_iter().collect()));
            }
            waits = awaited(self.ops, uses, &links);
        }
        let mut ready = Box::new(Ready {
            cause: Pin::default(),
            provenance: Pin::default(),
            meter,
            place,
            node,
            inputs: inputs(self.ops, uses, &links),
            read,
            witness: observed.as_deref().map(|v| self.ops.identity(v)),
            observed,
            found,
            waits,
            consulted,
        });
        let method = Method::of(self.ops, &ready.node);
        ready.cause = ready.digest(&method, links.iter().map(|link| link.declared(self.ops)))?;
        // Without a use that depends on a value alone they are the same.
        ready.provenance = match self.traces.covers(id) && links.iter().any(Link::is_value_only) {
            true => ready.digest(&method, links.iter().map(Link::complete))?,
            false => ready.cause,
        };
        Ok(Step::Ready(ready))
    }
    /// What there is under the topics that an operation watches.
    fn find<'r>(
        &self,
        open: impl Fn() -> Result<&'r Opened<'r, 'g>, Error>,
        (tick, id): Place,
    ) -> Result<Found<'g>, Refusal<O::Error>>
    where
        'g: 'r,
    {
        let mut found = Found::new();
        let index = self.graphs.index.as_ref();
        let watched = index.map_or(Ok(None), |index| index.watched_by(id))?;
        let watched = match watched {
            Some(watched) => watched,
            None => self
                .topics
                .watched_by(id, tick)
                .or_ask(self.meter)?
                .collect(),
        };
        for topic in watched {
            let mut ids = index.map_or(Ok(vec![]), |index| index.under(&topic))?;
            self.meter.read(ids.len())?;
            for id in self.topics.under(topic, tick).or_ask(self.meter)? {
                self.meter.read(1)?;
                ids.push(id);
            }
            ids.sort_unstable();
            let nodes = ids.into_iter().map(|id| open()?.node(id));
            found.insert(topic, nodes.collect::<Result<_, _>>()?);
        }
        Ok(found)
    }
    /// Take the result from what is saved, or find out whether the operation
    /// waits and what it costs to run.
    pub fn prepare(&self, ready: &Ready<'_, O::Value>) -> Asked<O> {
        ready.meter.proceed()?;
        let reads = ready.reads();
        let saved = self.saved.as_ref();
        let saved = saved.and_then(|saved| saved.recall(&ready.cause));
        // A changed decoder must not pass off another value under this cause.
        let is_true = |kept: &Kept<O::Value>| match &kept.held {
            Held::Value { identity, value } => identity.agrees(self.ops, value),
            Held::Pending(_) => false,
        };
        if let Some(kept) = saved.filter(is_true) {
            return Ok(Prepared::Done(Box::new(Done {
                kept,
                read: vec![],
                provenance: ready.provenance,
                outcome: Outcome::Recalled,
                took: None,
                work: one(reads, self.ops.cost(&ready.call())),
            })));
        }
        let call = ready.call();
        let (tick, node) = ready.place;
        if let Some(index) = &self.graphs.index {
            let uses: Vec<_> = ready.inputs.iter().map(|input| input.edge).collect();
            let state = || Ok(self.graphs.at(tick)?.graph().state());
            if !index.agrees(self.ops, &ready.node, &uses, state)? {
                return Err(Refusal::Redeclared { node, tick });
            }
        }
        let refuse = |error| Refusal::Operation { node, tick, error };
        let waits = self.ops.waits(&call).map_err(refuse)?;
        if !waits.is_empty() {
            let is_own = |wait: &Wait| match wait {
                Wait::Use(id) => call.inputs.iter().any(|input| input.edge.id == *id),
                Wait::Topic(topic) => call.found(topic).is_some(),
                Wait::Observation | Wait::Declaration => true,
            };
            return match waits.iter().all(is_own) {
                true => Ok(Prepared::Done(suspended(ready, waits))),
                false => Err(Refusal::Foreign { node, tick }),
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
            // Worked out only if something asks for it (#164).
            held: Held::Value {
                identity: Identity::later(),
                value: Arc::new(value),
            },
            seen: Seen::by(&Method::of(self.ops, &ready.node), ready)?.map(Arc::new),
        };
        Ok(Box::new(Done {
            kept,
            provenance: ready.provenance,
            outcome: Outcome::Ran,
            took,
            work,
            read: vec![],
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
        kept: Kept {
            cause,
            held,
            seen: None,
        },
        provenance: ready.provenance,
        outcome: Outcome::Suspended,
        took: None,
        work: one(ready.reads(), 0),
        read: ready.read.clone(),
    })
}
fn done<'k, V>(
    kept: Kept<V>,
    provenance: Pin,
    outcome: fn(Pin) -> Outcome,
    work: Work,
    read: Vec<Place>,
) -> Step<'k, V> {
    Step::Done(Box::new(Done {
        kept,
        provenance,
        outcome,
        took: None,
        work,
        read,
    }))
}
fn inputs<'c, O: Operations>(
    ops: &O,
    uses: &[Outgoing<'c>],
    links: &[Link<'c, O::Value>],
) -> Vec<Input<'c, O::Value>> {
    let pair = |(edge, link): (&Outgoing<'c>, &Link<'c, O::Value>)| {
        Input::told(*edge, link.read(), Some(link.declared(ops)))
    };
    uses.iter().zip(links).map(pair).collect()
}
