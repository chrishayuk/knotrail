//! A small evolution that waits, picks, learns and reads earlier ticks, with bounds on
//! what its calls may spend.
use knotrail::{compute::*, ordered2::*, Pin};
use std::{
    collections::BTreeMap,
    sync::{
        atomic::{AtomicU64, AtomicUsize, Ordering::Relaxed},
        Arc,
    },
};

/// Shows what was observed last and waits until something is.
pub const GIVEN: &str = "Given";
pub const SUM: &str = "Sum";
/// Reads only candidates that weigh more than its plain inputs.
pub const PICK: &str = "Pick";
/// Sets the weight at which the reader of [`LEARNED`] reads.
pub const LEARN: &str = "Learn";
/// Goes on until the caller stops the call.
pub const ENDLESS: &str = "Endless";

pub const READS: &str = "READS";
pub const OFFERS: &str = "OFFERS";
pub const DELAY: &str = "delay";
pub const LEARNED: u64 = 6;
pub const NODES: u64 = 8;
/// What a run costs for each use.
pub const COST: u64 = 3;
pub const LIMITS: Options = Options {
    operations: 1 << 20,
    workers: 1,
    remembered: 1 << 12,
    ..Options::DEFAULT
};

#[derive(Default)]
pub struct Toy {
    pub runs: AtomicUsize,
}
pub fn values<'c>(call: &'c Call<'_, f64>) -> impl Iterator<Item = f64> + 'c {
    let inputs = call.inputs.iter();
    inputs.filter_map(|i| Some(i.edge.weight * i.value()?))
}
impl Operations for Toy {
    type Value = f64;
    type Error = ();
    fn version(&self) -> Pin {
        [9; 32]
    }
    fn identity(&self, v: &f64) -> Pin {
        knotrail::pin(&v.to_bits().to_le_bytes())
    }
    fn delay(&self, edge: &Outgoing<'_>) -> u64 {
        match edge.record.get(DELAY) {
            Some(Value::Uint(ticks)) => ticks,
            _ => 0,
        }
    }
    fn is_candidate(&self, edge: &Outgoing<'_>) -> bool {
        edge.record.label == OFFERS
    }
    fn accepts_pending(&self, edge: &Outgoing<'_>) -> bool {
        self.delay(edge) > 0
    }
    /// Both kinds, so that some results keep their cause and not their record.
    fn dependence(&self, edge: &Outgoing<'_>, _: &Occurrence<'_>) -> Dependence {
        match edge.id.is_multiple_of(2) {
            true => Dependence::Value,
            false => Dependence::History,
        }
    }
    fn select(&self, call: &Call<'_, f64>) -> Result<Vec<u64>, ()> {
        let plain: f64 = values(call).sum();
        let edges = call.inputs.iter().map(|i| i.edge);
        let chosen = edges.filter(|e| self.is_candidate(e) && e.weight > plain);
        Ok(chosen.map(|e| e.id).collect())
    }
    fn waits(&self, call: &Call<'_, f64>) -> Result<Vec<Wait>, Self::Error> {
        let is_given = call.node.record.label == GIVEN;
        Ok(
            match is_given && call.observed.is_none() && values(call).count() == 0 {
                true => vec![Wait::Observation],
                false => vec![],
            },
        )
    }
    fn cost(&self, call: &Call<'_, f64>) -> u64 {
        COST * call.inputs.len() as u64
    }
    fn run(&self, call: Call<'_, f64>) -> Result<f64, ()> {
        self.runs.fetch_add(1, Relaxed);
        while call.node.record.label == ENDLESS && !call.is_stopped() {}
        let sum = values(&call).sum();
        Ok(call.observed.copied().unwrap_or(sum))
    }
}
impl Evolve for Toy {
    fn is_editor(&self, node: &Occurrence<'_>) -> bool {
        node.record.label == LEARN
    }
    fn edits(&self, _: &Occurrence<'_>, value: &f64) -> Vec<Edit> {
        vec![Edit::SetRow(LEARNED, learned(*value))]
    }
}
pub fn node(id: u64, label: &str) -> Edit {
    Edit::PutNode(id, Body::new(label, 1, &[]).unwrap())
}
pub fn wire(id: u64, target: u64, role: &str, delay: u64, weight: f64) -> EdgeDecl {
    EdgeDecl {
        id,
        target,
        port: 0,
        weight,
        body: Body::new(role, 1, &[(DELAY, Value::Uint(delay))]).unwrap(),
    }
}
/// Two uses of one target, so equal connections occur.
pub fn learned(weight: f64) -> Vec<EdgeDecl> {
    let each = |id| wire(id, 3, READS, 0, weight);
    vec![each(60), each(61)]
}
/// 1 and 2 are given, 3 sums them, 4 picks, 5 learns from 3, 6 reads 3 with
/// the learned weight, 7 adds 6 up over time and 8 reads 7 and 4.
pub fn edits() -> Vec<Edit> {
    let labels = [GIVEN, GIVEN, SUM, PICK, LEARN, SUM, SUM, SUM];
    let nodes = (1..).zip(labels).map(|(id, label)| node(id, label));
    let rows = [
        (1, vec![wire(10, 1, READS, 1, 1.0)]),
        (2, vec![wire(20, 2, READS, 1, 1.0)]),
        (
            3,
            vec![wire(30, 1, READS, 0, 1.0), wire(31, 2, READS, 0, 0.5)],
        ),
        (
            4,
            vec![
                wire(40, 1, READS, 0, 1.0),
                wire(41, 2, OFFERS, 0, 2.0),
                wire(42, 3, OFFERS, 0, 8.0),
            ],
        ),
        (5, vec![wire(50, 3, READS, 0, 1.0)]),
        (6, learned(1.0)),
        (
            7,
            vec![wire(70, 6, READS, 0, 1.0), wire(71, 7, READS, 1, 1.0)],
        ),
        (
            8,
            vec![wire(80, 7, READS, 0, 1.0), wire(81, 4, READS, 0, 1.0)],
        ),
    ];
    let rows = rows.into_iter().map(|(id, row)| Edit::SetRow(id, row));
    nodes.chain(rows).collect()
}
pub fn build(store: &mut Store<'_>, edits: &[Edit]) -> Pin {
    commit(store, &[], edits).unwrap().admit(store).unwrap()
}
#[derive(Clone, Copy, Debug)]
pub enum Step {
    Observe(&'static [(u64, f64)]),
    Intervene(u64, u64, Option<f64>),
    Withdraw(u64, u64),
    Reinstate(u64, u64),
    /// Learn again from a graph that offers more, or from the first one.
    Rebase(bool),
}
/// Waiting, waking, learning, and changes to the past in both directions.
pub const STEPS: [Step; 11] = [
    Step::Observe(&[(1, 1.0)]),
    Step::Observe(&[(2, 2.0)]),
    Step::Observe(&[(1, 3.0)]),
    Step::Observe(&[]),
    Step::Intervene(1, 3, Some(5.0)),
    Step::Intervene(1, 3, None),
    Step::Withdraw(1, 2),
    Step::Reinstate(1, 2),
    Step::Observe(&[(2, 0.25)]),
    Step::Rebase(true),
    Step::Rebase(false),
];
pub type Outcome = Result<(), Refusal<()>>;
pub struct World {
    pub store: Store<'static>,
    pub e: Evolution<Toy>,
    /// The first graph, and one with another weight and a longer delay.
    pub bases: [Pin; 2],
}
impl World {
    pub fn new(limits: Options) -> Self {
        let mut store = Store::new();
        let base = build(&mut store, &edits());
        let changed = [
            Edit::ReplaceEdge(wire(30, 1, READS, 0, 3.0)),
            Edit::ReplaceEdge(wire(71, 7, READS, 2, 1.0)),
        ];
        let other = commit(&store, &[base], &changed).unwrap();
        let bases = [base, other.admit(&mut store).unwrap()];
        let graph = Graph::open(&store, base).unwrap();
        let e = Evolution::new(Toy::default(), &graph, limits).unwrap();
        Self { store, e, bases }
    }
    /// The world before one of the steps.
    pub fn before(limits: Options, step: usize) -> Self {
        let mut world = Self::new(limits);
        STEPS[..step].iter().for_each(|s| world.take(*s).unwrap());
        world
    }
    pub fn take(&mut self, step: Step) -> Outcome {
        let (e, store) = (&mut self.e, &mut self.store);
        match step {
            Step::Observe(values) => e.observe(store, values.iter().copied()),
            Step::Intervene(tick, node, value) => e.intervene(store, tick, node, value),
            Step::Withdraw(tick, node) => e.withdraw(store, tick, node),
            Step::Reinstate(tick, node) => e.reinstate(store, tick, node),
            Step::Rebase(is_other) => e.rebase(store, self.bases[usize::from(is_other)]),
        }
        .map(|_| ())
    }
    pub fn spent(&self) -> Spent {
        self.e.session().spent()
    }
    /// Everything a caller can see, except what is remembered. A call that
    /// ended early may leave more to reuse, which only makes others cheaper.
    pub fn seen(&self) -> Seen {
        let s = self.e.session();
        let places = (0..s.ticks()).flat_map(|t| (1..=NODES).map(move |id| (t, id)));
        let at = |(tick, id)| {
            let status = format!("{:?}", s.status(tick, id));
            (
                (tick, id),
                (status, s.cause(tick, id), s.provenance(tick, id)),
            )
        };
        let pins = (0..s.ticks()).map(|tick| s.revision_at(tick)).collect();
        (places.map(at).collect(), pins, s.revision(), s.retained())
    }
}
pub type Results = BTreeMap<(u64, u64), (String, Option<Pin>, Option<Pin>)>;
pub type Seen = (Results, Vec<Option<Pin>>, Pin, usize);

/// Stops when it has been asked this many times before.
pub fn after(asked: u64) -> Stop {
    let count = AtomicU64::new(0);
    Arc::new(move || count.fetch_add(1, Relaxed) >= asked)
}
pub const RESOURCES: [Resource; 5] = [
    Resource::Operations,
    Resource::Reads,
    Resource::Cost,
    Resource::Bytes,
    Resource::Edits,
];
pub fn field(work: &mut Work, resource: Resource) -> &mut u64 {
    match resource {
        Resource::Operations => &mut work.operations,
        Resource::Reads => &mut work.reads,
        Resource::Cost => &mut work.cost,
        Resource::Bytes => &mut work.bytes,
        Resource::Edits => &mut work.edits,
        other => panic!("no field for {other}"),
    }
}
pub fn measured(spent: &mut Spent, measure: Measure) -> &mut Work {
    match measure {
        Measure::Logical => &mut spent.logical,
        Measure::Physical => &mut spent.physical,
        other => panic!("no such work: {other}"),
    }
}
pub fn only(measure: Measure, resource: Resource, most: u64) -> Budget {
    let mut budget = Budget::UNLIMITED;
    let work = match measure {
        Measure::Logical => &mut budget.logical,
        Measure::Physical => &mut budget.physical,
        other => panic!("no such work: {other}"),
    };
    *field(work, resource) = most;
    budget
}
/// Do a step in a session, given the first graph and the other one.
pub fn take(s: &mut Session<Toy>, graphs: &[Graph<'_>; 2], step: Step) -> Outcome {
    let g = graphs.iter().find(|g| g.commit() == s.revision()).unwrap();
    match step {
        Step::Observe(values) => s.observe(g, values.iter().copied()),
        Step::Intervene(tick, node, value) => s.intervene(g, tick, node, value),
        Step::Withdraw(tick, node) => s.withdraw(g, tick, node),
        Step::Reinstate(tick, node) => s.reinstate(g, tick, node),
        Step::Rebase(is_other) => s.revise(&graphs[usize::from(is_other)]),
    }
    .map(|_| ())
}
/// A session before one of the steps.
pub fn session_before(limits: Options, graphs: &[Graph<'_>; 2], step: usize) -> Session<Toy> {
    let mut s = Session::new(Toy::default(), &graphs[0], limits).unwrap();
    let steps = STEPS[..step].iter();
    steps.for_each(|step| take(&mut s, graphs, *step).unwrap());
    s
}
pub fn has_lost(s: &Session<Toy>) -> bool {
    let mut places = (0..s.ticks()).flat_map(|t| (1..=NODES).map(move |id| (t, id)));
    places.any(|(tick, id)| s.status(tick, id) == Some(Status::Lost))
}
