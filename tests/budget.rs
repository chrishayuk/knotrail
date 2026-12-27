#![cfg(all(feature = "compute", feature = "sqlite"))]
//! Bounds and stops. A refused call must leave everything as it was wherever
//! it ends, and what a caller may do must not depend on what is cached.
use knotrail::{compute::*, ordered2::*, Pin};
use std::{
    collections::BTreeMap,
    env, fs, process,
    sync::{
        atomic::{AtomicU64, AtomicUsize, Ordering::Relaxed},
        Arc,
    },
};

/// Shows what was observed last and waits until something is.
const GIVEN: &str = "Given";
const SUM: &str = "Sum";
/// Reads only candidates that weigh more than its plain inputs.
const PICK: &str = "Pick";
/// Sets the weight at which the reader of [`LEARNED`] reads.
const LEARN: &str = "Learn";
/// Goes on until the caller stops the call.
const ENDLESS: &str = "Endless";

const READS: &str = "READS";
const OFFERS: &str = "OFFERS";
const DELAY: &str = "delay";
const LEARNED: u64 = 6;
const NODES: u64 = 8;
/// What a run costs for each use.
const COST: u64 = 3;
const LIMITS: Options = Options {
    operations: 1 << 20,
    workers: 1,
    remembered: 1 << 12,
    ..Options::DEFAULT
};

#[derive(Default)]
struct Toy {
    runs: AtomicUsize,
}
fn values<'c>(call: &'c Call<'_, f64>) -> impl Iterator<Item = f64> + 'c {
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
fn node(id: u64, label: &str) -> Edit {
    Edit::PutNode(id, Body::new(label, 1, &[]).unwrap())
}
fn wire(id: u64, target: u64, role: &str, delay: u64, weight: f64) -> EdgeDecl {
    EdgeDecl {
        id,
        target,
        port: 0,
        weight,
        body: Body::new(role, 1, &[(DELAY, Value::Uint(delay))]).unwrap(),
    }
}
/// Two uses of one target, so equal connections occur.
fn learned(weight: f64) -> Vec<EdgeDecl> {
    let each = |id| wire(id, 3, READS, 0, weight);
    vec![each(60), each(61)]
}
/// 1 and 2 are given, 3 sums them, 4 picks, 5 learns from 3, 6 reads 3 with
/// the learned weight, 7 adds 6 up over time and 8 reads 7 and 4.
fn edits() -> Vec<Edit> {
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
fn build(store: &mut Store<'_>, edits: &[Edit]) -> Pin {
    commit(store, &[], edits).unwrap().admit(store).unwrap()
}
#[derive(Clone, Copy, Debug)]
enum Step {
    Observe(&'static [(u64, f64)]),
    Intervene(u64, u64, Option<f64>),
    Withdraw(u64, u64),
    Reinstate(u64, u64),
    /// Learn again from a graph that offers more, or from the first one.
    Rebase(bool),
}
/// Waiting, waking, learning, and changes to the past in both directions.
const STEPS: [Step; 11] = [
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
type Outcome = Result<(), Refusal<()>>;
struct World {
    store: Store<'static>,
    e: Evolution<Toy>,
    /// The first graph, and one with another weight and a longer delay.
    bases: [Pin; 2],
}
impl World {
    fn new(limits: Options) -> Self {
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
    fn before(limits: Options, step: usize) -> Self {
        let mut world = Self::new(limits);
        STEPS[..step].iter().for_each(|s| world.take(*s).unwrap());
        world
    }
    fn take(&mut self, step: Step) -> Outcome {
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
    fn spent(&self) -> Spent {
        self.e.session().spent()
    }
    /// Everything a caller can see, except what is remembered. A call that
    /// ended early may leave more to reuse, which only makes others cheaper.
    fn seen(&self) -> Seen {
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
type Results = BTreeMap<(u64, u64), (String, Option<Pin>, Option<Pin>)>;
type Seen = (Results, Vec<Option<Pin>>, Pin, usize);

/// Stops when it has been asked this many times before.
fn after(asked: u64) -> Stop {
    let count = AtomicU64::new(0);
    Arc::new(move || count.fetch_add(1, Relaxed) >= asked)
}
const RESOURCES: [Resource; 5] = [
    Resource::Operations,
    Resource::Reads,
    Resource::Cost,
    Resource::Bytes,
    Resource::Edits,
];
fn field(work: &mut Work, resource: Resource) -> &mut u64 {
    match resource {
        Resource::Operations => &mut work.operations,
        Resource::Reads => &mut work.reads,
        Resource::Cost => &mut work.cost,
        Resource::Bytes => &mut work.bytes,
        Resource::Edits => &mut work.edits,
        other => panic!("no field for {other}"),
    }
}
fn measured(spent: &mut Spent, measure: Measure) -> &mut Work {
    match measure {
        Measure::Logical => &mut spent.logical,
        Measure::Physical => &mut spent.physical,
        other => panic!("no such work: {other}"),
    }
}
fn only(measure: Measure, resource: Resource, most: u64) -> Budget {
    let mut budget = Budget::UNLIMITED;
    let work = match measure {
        Measure::Logical => &mut budget.logical,
        Measure::Physical => &mut budget.physical,
        other => panic!("no such work: {other}"),
    };
    *field(work, resource) = most;
    budget
}

#[test]
fn a_call_can_stop_at_every_point_and_then_be_repeated() {
    let mut stops = 0;
    for workers in [1, 3] {
        let limits = Options { workers, ..LIMITS };
        for (index, step) in STEPS.into_iter().enumerate() {
            let mut whole = World::before(limits.clone(), index);
            whole.take(step).unwrap();
            // The same world is stopped again and again, so nothing may add up.
            let mut world = World::before(limits.clone(), index);
            let before = world.seen();
            for asked in 0.. {
                let stop = Some(after(asked));
                world.e.change_options(|o| {
                    o.budget = Budget {
                        stop,
                        ..Budget::UNLIMITED
                    }
                });
                match world.take(step) {
                    Ok(()) => break,
                    Err(refusal) => assert_eq!(refusal, Refusal::Stopped),
                }
                assert!(world.seen() == before, "{step:?} after {asked}");
                stops += 1;
            }
            assert!(world.seen() == whole.seen());
            let (retried, whole) = (world.spent(), whole.spent());
            assert_eq!(retried.logical, whole.logical);
            assert!(retried.physical.operations <= whole.physical.operations);
        }
    }
    assert!(stops > 500, "{stops}");
}
/// Every bound below the given one that can make a difference.
fn smaller(resource: Resource, needed: u64) -> impl Iterator<Item = u64> {
    let step = match resource {
        Resource::Bytes => size_of::<f64>(),
        _ => 1,
    };
    (0..needed).step_by(step)
}
#[test]
fn a_call_ends_at_every_smaller_budget_and_fits_the_exact_one() {
    let mut refusals = 0;
    for (index, step) in STEPS.into_iter().enumerate() {
        let mut whole = World::before(LIMITS, index);
        whole.take(step).unwrap();
        let (seen, mut spent) = (whole.seen(), whole.spent());
        let before = World::before(LIMITS, index).seen();
        for measure in [Measure::Logical, Measure::Physical] {
            for resource in RESOURCES {
                let needed = *field(measured(&mut spent, measure), resource);
                for most in smaller(resource, needed) {
                    let mut world = World::before(LIMITS, index);
                    world
                        .e
                        .change_options(|o| o.budget = only(measure, resource, most));
                    let refusal = world.take(step).unwrap_err();
                    assert_eq!(refusal, Refusal::Budget(measure, resource));
                    assert!(world.seen() == before, "{step:?} {resource:?} {most}");
                    let spent = *field(measured(&mut world.spent(), measure), resource);
                    assert!(spent <= most);

                    world.e.change_options(|o| o.budget = Budget::UNLIMITED);
                    world.take(step).unwrap();
                    assert!(world.seen() == seen);
                    assert_eq!(world.spent().logical, whole.spent().logical);
                    refusals += 1;
                }
                let mut world = World::before(LIMITS, index);
                world
                    .e
                    .change_options(|o| o.budget = only(measure, resource, needed));
                world.take(step).unwrap();
                assert!(world.seen() == seen);
            }
        }
    }
    assert!(refusals > 1000, "{refusals}");
}
#[test]
fn caches_and_workers_change_physical_work_only() {
    let forgetful = Options {
        remembered: 0,
        ..LIMITS
    };
    let busy = Options {
        workers: 4,
        ..LIMITS
    };
    let mut saved = 0;
    for (index, step) in STEPS.into_iter().enumerate() {
        let spend = |limits| {
            let mut world = World::before(limits, index);
            world.take(step).unwrap();
            world.spent()
        };
        let (cached, plain, busy) = (spend(LIMITS), spend(forgetful.clone()), spend(busy.clone()));
        assert_eq!(cached.logical, plain.logical, "{step:?}");
        assert_eq!(cached, busy);
        saved += plain.physical.operations - cached.physical.operations;
        for resource in RESOURCES {
            let needed = *field(&mut cached.logical.clone(), resource);
            for most in smaller(resource, needed + 1) {
                let refuse = |limits| {
                    let mut world = World::before(limits, index);
                    world
                        .e
                        .change_options(|o| o.budget = only(Measure::Logical, resource, most));
                    (world.take(step), world.spent().logical)
                };
                assert_eq!(refuse(LIMITS), refuse(forgetful.clone()), "{step:?} {most}");
            }
        }
    }
    assert!(saved > 0);
}
struct Bits;
impl Codec for Bits {
    type Value = f64;
    fn version(&self) -> Pin {
        knotrail::pin(b"binary64, little endian")
    }
    fn encode(&self, v: &f64) -> Vec<u8> {
        v.to_bits().to_le_bytes().to_vec()
    }
    fn decode(&self, bytes: &[u8]) -> Option<f64> {
        Some(f64::from_bits(u64::from_le_bytes(bytes.try_into().ok()?)))
    }
}
#[test]
fn an_archive_saves_operations_but_no_allowance() {
    const NAME: &str = "main";
    let mut store = Store::new();
    let base = build(&mut store, &edits());
    let graph = Graph::open(&store, base).unwrap();
    let mut s = Session::new(Toy::default(), &graph, LIMITS).unwrap();
    s.observe(&graph, [(1, 1.0), (2, 2.0)]).unwrap();
    s.observe(&graph, []).unwrap();
    let dir = env::temp_dir().join(format!("knotrail-budget-{}", process::id()));
    fs::create_dir(&dir).unwrap();
    let spend = |room| {
        let file = dir.join(format!("{room}"));
        let archive = Arc::new(Archive::open(&file, Bits, room).unwrap());
        archive.save(NAME, &s).unwrap();
        let resumed = archive.resume(NAME, Toy::default(), &store, LIMITS);
        let mut resumed = resumed.unwrap().unwrap();
        resumed.settle(&graph).unwrap();
        resumed.spent()
    };
    let (full, empty) = (spend(1 << 20), spend(0));
    fs::remove_dir_all(&dir).unwrap();
    assert_eq!(full.logical, empty.logical);
    assert_eq!(full.physical.operations, 0);
    assert!(empty.physical.operations > 0);
}
/// Occurrences in a chain in which each reads the one before.
fn chain(length: u64) -> Vec<Edit> {
    let mut edits = vec![node(1, GIVEN)];
    for id in 2..=length {
        edits.push(node(id, SUM));
        edits.push(Edit::SetRow(id, vec![wire(id, id - 1, READS, 0, 1.0)]));
    }
    edits
}
#[test]
fn a_whole_wake_up_shares_one_budget() {
    const LENGTH: u64 = 10;
    let mut store = Store::new();
    let base = build(&mut store, &chain(LENGTH));
    let graph = Graph::open(&store, base).unwrap();
    let mut s = Session::new(Toy::default(), &graph, LIMITS).unwrap();
    s.observe(&graph, []).unwrap();
    // Everything was asked and nothing ran.
    let waiting = s.spent();
    assert_eq!(waiting.logical.operations, LENGTH);
    assert_eq!(waiting.logical.cost, 0);
    assert_eq!(waiting.physical.operations, 0);

    s.change_options(|o| o.budget = only(Measure::Logical, Resource::Operations, LENGTH - 1));
    let refusal = s.observe(&graph, [(1, 4.0)]).unwrap_err();
    assert_eq!(
        refusal,
        Refusal::Budget(Measure::Logical, Resource::Operations)
    );
    assert_eq!(s.ticks(), 1);
    s.change_options(|o| o.budget = only(Measure::Logical, Resource::Operations, LENGTH));
    s.observe(&graph, [(1, 4.0)]).unwrap();
    assert_eq!(s.value(1, LENGTH), Some(&4.0));
    let woken = s.spent();
    let expected = Work {
        operations: LENGTH,
        reads: LENGTH - 1,
        cost: COST * (LENGTH - 1),
        bytes: 8 * LENGTH,
        edits: 0,
    };
    assert_eq!(woken.logical, expected);
    // Each link is seen from its target and in its row to find what to wake,
    // and then twice more, before and after its target has a result.
    let reads = 4 * expected.reads;
    assert_eq!(woken.physical.reads, reads);
    assert_eq!(
        Work {
            reads: expected.reads,
            ..woken.physical
        },
        expected
    );
}
#[test]
fn proposed_edits_count_once_an_editor_has_a_result() {
    let mut world = World::new(LIMITS);
    let mut edits = vec![];
    for step in &STEPS[..3] {
        world.take(*step).unwrap();
        let spent = world.spent();
        assert_eq!(spent.logical.edits, spent.physical.edits);
        edits.push(spent.logical.edits);
    }
    // It waits for the second source at first.
    assert_eq!(edits, [0, 1, 1]);
}
#[test]
fn changes_taken_back_are_counted() {
    let mut world = World::before(LIMITS, 4);
    world
        .e
        .change_options(|o| o.budget = only(Measure::Logical, Resource::Edits, 0));
    world.take(STEPS[4]).unwrap_err();
    assert!(world.spent().undone > 0);
    world.e.change_options(|o| o.budget = Budget::UNLIMITED);
    world.take(STEPS[4]).unwrap();
    assert_eq!(world.spent().undone, 0);
}
#[test]
fn uses_that_are_not_read_still_count() {
    let mut store = Store::new();
    let row = vec![
        wire(1, 1, READS, 0, 1.0),
        wire(2, 1, OFFERS, 0, 2.0),
        wire(3, 1, OFFERS, 0, 0.5),
    ];
    let edits = [node(1, GIVEN), node(2, PICK), Edit::SetRow(2, row)];
    let base = build(&mut store, &edits);
    let graph = Graph::open(&store, base).unwrap();
    let mut s = Session::new(Toy::default(), &graph, LIMITS).unwrap();
    s.observe(&graph, [(1, 1.0)]).unwrap();
    assert_eq!(s.value(0, 2), Some(&3.0));
    assert_eq!(s.spent().logical.reads, 3);
    // To find the reader: three uses of the target and the reader's row. Then
    // the row twice, since the first look only finds that the target is needed,
    // and the one candidate that was selected.
    assert_eq!(s.spent().physical.reads, 3 + 3 + 3 + 3 + 1);
}
#[test]
fn work_that_does_not_fit_never_starts() {
    let mut store = Store::new();
    let base = build(&mut store, &chain(2));
    let graph = Graph::open(&store, base).unwrap();
    let mut s = Session::new(Toy::default(), &graph, LIMITS).unwrap();
    s.change_options(|o| o.budget = only(Measure::Physical, Resource::Cost, COST - 1));
    s.observe(&graph, [(1, 1.0)]).unwrap_err();
    // Only the source ran, which costs nothing.
    assert_eq!(s.operations().runs.load(Relaxed), 1);
}
#[test]
fn a_running_operation_can_notice_the_stop() {
    let mut store = Store::new();
    let base = build(&mut store, &[node(1, ENDLESS)]);
    let graph = Graph::open(&store, base).unwrap();
    let mut s = Session::new(Toy::default(), &graph, LIMITS).unwrap();
    s.change_options(|o| {
        o.budget = Budget {
            stop: Some(after(100)),
            ..Budget::UNLIMITED
        }
    });
    // It returned a result, which must not be kept.
    assert_eq!(s.observe(&graph, []).unwrap_err(), Refusal::Stopped);
    assert_eq!(s.operations().runs.load(Relaxed), 1);
    assert_eq!(s.ticks(), 0);
}
#[test]
fn comparing_commits_counts_and_can_be_refused() {
    let mut store = Store::new();
    let base = build(&mut store, &chain(3000));
    let next = commit(&store, &[base], &[Edit::RemoveEdge(1500)]).unwrap();
    let next = next.admit(&mut store).unwrap();
    let open = |pin| Graph::open(&store, pin).unwrap();
    let mut s = Session::new(Toy::default(), &open(base), LIMITS).unwrap();
    // Without a tick there is nothing to do but compare.
    s.revise(&open(next)).unwrap();
    let spent = s.spent();
    assert_eq!(spent.logical, Work::default());
    let reads = spent.physical.reads;
    // Two chunks of at most 128 uses each, whatever the size of the graph.
    assert!((1..=256).contains(&reads), "{reads}");

    // Going back also searches the use that returns for a delay.
    s.revise(&open(base)).unwrap();
    assert_eq!(s.spent().physical.reads, reads + 1);
    s.change_options(|o| o.budget = only(Measure::Physical, Resource::Reads, reads - 1));
    let refusal = s.revise(&open(next)).unwrap_err();
    assert_eq!(refusal, Refusal::Budget(Measure::Physical, Resource::Reads));
    assert_eq!(s.revision(), base);
    s.change_options(|o| o.budget = only(Measure::Physical, Resource::Reads, reads));
    s.revise(&open(next)).unwrap();
    assert_eq!(s.revision(), next);
}
#[test]
fn deriving_saved_graphs_again_can_be_bounded_and_repeated() {
    const NAME: &str = "world";
    let dir = std::env::temp_dir().join(format!("knotrail-bounded-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let world = World::before(LIMITS, 4);
    let open = || Archive::open(&dir.join("archive"), Bits, 0).unwrap();
    Arc::new(open()).save_evolution(NAME, &world.e).unwrap();
    let resume = |budget| {
        let mut store = Store::new();
        build(&mut store, &edits());
        let options = Options { budget, ..LIMITS };
        Arc::new(open()).resume_evolution(NAME, Toy::default(), &mut store, options)
    };
    let (whole, _) = resume(Budget::UNLIMITED).unwrap().unwrap();
    let Work {
        operations: whole,
        reads,
        ..
    } = whole.session().spent().physical;
    assert!(whole > 0);
    // Creating the session and deriving the graphs share one budget.
    let base = Graph::open(&world.store, world.e.session().revision_at(0).unwrap()).unwrap();
    let created = Session::new(Toy::default(), &base, LIMITS).unwrap();
    assert!(reads > created.spent().physical.reads && created.spent().physical.reads > 0);
    assert!(resume(only(Measure::Physical, Resource::Reads, reads)).is_ok());
    let refused = resume(only(Measure::Physical, Resource::Reads, reads - 1));
    let refusal = Refusal::Budget(Measure::Physical, Resource::Reads);
    assert!(matches!(refused, Err(Unresumed::Refused(r)) if r == refusal));
    for most in 0..whole {
        let refused = resume(only(Measure::Physical, Resource::Operations, most));
        let refusal = Refusal::Budget(Measure::Physical, Resource::Operations);
        assert!(matches!(refused, Err(Unresumed::Refused(r)) if r == refusal));
    }
    let exact = only(Measure::Physical, Resource::Operations, whole);
    let (mut back, _) = resume(exact).unwrap().unwrap();
    assert_eq!(back.session().revision(), world.e.session().revision());
    let mut store = world.store;
    // The bound stays until it is changed. A tick runs only what is new, so it
    // needs less than resuming did.
    assert_eq!(back.options().budget.physical.operations, whole);
    back.observe(&mut store, []).unwrap();
    // A tick is refused under every bound below what it needs.
    let expected = Refusal::Budget(Measure::Physical, Resource::Operations);
    let needed = (0..=whole).find(|most| {
        let bound = only(Measure::Physical, Resource::Operations, *most);
        back.change_options(|o| o.budget = bound);
        let refused = back.observe(&mut store, []).err();
        assert!(refused.as_ref().is_none_or(|refusal| *refusal == expected));
        refused.is_none()
    });
    let run = back.session().spent().physical.operations;
    assert!(run > 0 && needed == Some(run), "{needed:?}, {run}");
    back.change_options(|o| o.budget = Budget::UNLIMITED);
    back.settle(&store).unwrap();
    for _ in 0..3 {
        back.observe(&mut store, []).unwrap();
    }
    fs::remove_dir_all(&dir).unwrap();
}
#[test]
fn a_first_tick_can_stop_before_each_operation_that_it_lists() {
    let mut store = Store::new();
    let tip = build(&mut store, &edits());
    let graph = Graph::open(&store, tip).unwrap();
    let mut session = Session::new(Toy::default(), &graph, LIMITS).unwrap();
    for asked in 0..NODES {
        session.change_options(|o| {
            o.budget = Budget {
                stop: Some(after(asked)),
                ..Budget::UNLIMITED
            }
        });
        let refusal = session.observe(&graph, []).unwrap_err();
        assert_eq!(refusal, Refusal::Stopped);
        // It had not gone on to look for what reads them.
        assert_eq!(session.spent(), Spent::default(), "after {asked}");
    }
}
#[test]
fn creating_a_session_can_be_bounded_and_stopped() {
    let mut store = Store::new();
    let tip = build(&mut store, &edits());
    let graph = Graph::open(&store, tip).unwrap();
    let create = |budget| Session::new(Toy::default(), &graph, Options { budget, ..LIMITS });
    let (_, uses) = graph.counts().unwrap();
    let whole = create(Budget::UNLIMITED).unwrap().spent().physical;
    assert_eq!(whole.reads, uses);
    for most in 0..uses {
        let refusal = create(only(Measure::Physical, Resource::Reads, most)).err();
        let expected = Refusal::Budget(Measure::Physical, Resource::Reads);
        assert_eq!(refusal, Some(expected));
    }
    let exact = only(Measure::Physical, Resource::Reads, uses);
    // The budget stays in force for the calls that follow.
    let mut session = create(exact.clone()).unwrap();
    session.observe(&graph, []).unwrap_err();
    session.change_options(|o| o.budget = Budget::UNLIMITED);
    session.observe(&graph, []).unwrap();
    for asked in 0..NODES {
        let stop = Some(after(asked));
        let stopped = create(Budget {
            stop,
            ..Budget::UNLIMITED
        });
        assert_eq!(stopped.err(), Some(Refusal::Stopped));
    }
}
/// The editors are found while it is created, and learn as they would without
/// a budget.
#[test]
fn creating_an_evolution_can_be_bounded_and_stopped() {
    let mut store = Store::new();
    let tip = build(&mut store, &edits());
    let graph = Graph::open(&store, tip).unwrap();
    let create = |budget| Evolution::new(Toy::default(), &graph, Options { budget, ..LIMITS });
    let (_, uses) = graph.counts().unwrap();
    let whole = create(Budget::UNLIMITED).unwrap();
    assert_eq!(whole.session().spent().physical.reads, uses);
    for most in 0..uses {
        let refusal = create(only(Measure::Physical, Resource::Reads, most)).err();
        let expected = Refusal::Budget(Measure::Physical, Resource::Reads);
        assert_eq!(refusal, Some(expected));
    }
    for asked in 0..NODES {
        let stop = Some(after(asked));
        let stopped = create(Budget {
            stop,
            ..Budget::UNLIMITED
        });
        assert_eq!(stopped.err(), Some(Refusal::Stopped));
    }
    let bounded = create(only(Measure::Physical, Resource::Reads, uses)).unwrap();
    let ends = [whole, bounded].map(|mut e| {
        // The budget that it was created under holds until it is changed.
        let is_bounded = e.session().options().budget.physical.reads == uses;
        let first = e.observe(&mut store, [(1, 1.0), (2, 2.0)]);
        assert_eq!(first.is_err(), is_bounded);
        e.change_options(|o| o.budget = Budget::UNLIMITED);
        if is_bounded {
            e.observe(&mut store, [(1, 1.0), (2, 2.0)]).unwrap();
        }
        e.observe(&mut store, [(1, 3.0)]).unwrap();
        let s = e.session();
        let causes: Vec<_> = (1..=NODES).map(|id| s.cause(1, id)).collect();
        assert_ne!(s.revision(), tip);
        (s.revision(), causes)
    });
    assert_eq!(ends[0], ends[1]);
}
#[test]
fn resuming_can_stop_at_every_point_and_then_be_repeated() {
    const NAME: &str = "session";
    const TICKS: u64 = 5;
    let dir = env::temp_dir().join(format!("knotrail-resuming-{}", process::id()));
    fs::create_dir(&dir).unwrap();
    let mut store = Store::new();
    let tip = build(&mut store, &edits());
    let graph = Graph::open(&store, tip).unwrap();
    let mut session = Session::new(Toy::default(), &graph, LIMITS).unwrap();
    for tick in 0..TICKS {
        session.observe(&graph, [(1, tick as f64)]).unwrap();
    }
    let archive = Arc::new(Archive::open(&dir.join("archive"), Bits, 1 << 20).unwrap());
    archive.save(NAME, &session).unwrap();
    let mut stops = 0;
    let mut back = loop {
        let budget = Budget {
            stop: Some(after(stops)),
            ..Budget::UNLIMITED
        };
        match archive.resume(NAME, Toy::default(), &store, Options { budget, ..LIMITS }) {
            Ok(session) => break session.unwrap(),
            Err(Unresumed::Refused(refusal)) => assert_eq!(refusal, Refusal::Stopped),
            Err(other) => panic!("{other:?}"),
        }
        stops += 1;
    };
    // Before each tick and each row. Marking them all takes no walk of its own.
    assert!(stops >= TICKS + NODES, "{stops}");
    back.change_options(|o| o.budget = Budget::UNLIMITED);
    back.settle(&graph).unwrap();
    assert_eq!(back.ticks(), TICKS);
    for (tick, node) in (0..TICKS).flat_map(|t| (1..=NODES).map(move |n| (t, n))) {
        assert_eq!(back.value(tick, node), session.value(tick, node));
    }
    fs::remove_dir_all(&dir).unwrap();
}
