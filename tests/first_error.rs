#![cfg(feature = "compute")]
//! After an operation refuses, the consumer's code is not called again.
use knotrail::{
    compute::{Budget, Call, Evaluation, Operations, Options, Refusal, Schedule, Session, Wait},
    ordered2::{commit, Body, EdgeDecl, Edit, Graph, Outgoing, Store},
    snapshot::{pin, Id, Pin},
};
use std::{
    collections::BTreeSet,
    sync::atomic::{AtomicU64, Ordering::SeqCst},
    sync::{Arc, Mutex},
};

/// Independent operations, all in the first wave.
const WIDTH: u64 = 128;
/// Reads all of them.
const TOTAL: Id = WIDTH + 1;
const NOBODY: Id = 0;
const LIMITS: Options = Options {
    operations: usize::MAX,
    workers: 1,
    remembered: 1 << 20,
    ..Options::DEFAULT
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Asked {
    Select,
    Waits,
    Cost,
    Run,
}
#[derive(Default)]
struct Log {
    calls: Mutex<Vec<(Asked, Id)>>,
    /// Which operation refuses to run, and which refuses to select.
    fails_to_run: AtomicU64,
    fails_to_select: AtomicU64,
}
struct Logged(Arc<Log>);
impl Logged {
    fn note(&self, asked: Asked, id: Id) {
        self.0.calls.lock().unwrap().push((asked, id));
    }
}
impl Operations for Logged {
    type Value = u64;
    type Error = Id;
    fn version(&self) -> Pin {
        [1; 32]
    }
    fn identity(&self, value: &u64) -> Pin {
        pin(&value.to_le_bytes())
    }
    /// Only so that every operation is asked to select.
    fn is_candidate(&self, _: &Outgoing<'_>) -> bool {
        true
    }
    fn select(&self, call: &Call<'_, u64>) -> Result<Vec<Id>, Id> {
        self.note(Asked::Select, call.node.id);
        match self.0.fails_to_select.load(SeqCst) == call.node.id {
            true => Err(call.node.id),
            false => Ok(call.inputs.iter().map(|input| input.edge.id).collect()),
        }
    }
    fn waits(&self, call: &Call<'_, u64>) -> Result<Vec<Wait>, Self::Error> {
        self.note(Asked::Waits, call.node.id);
        Ok(vec![])
    }
    fn cost(&self, call: &Call<'_, u64>) -> u64 {
        self.note(Asked::Cost, call.node.id);
        1
    }
    fn run(&self, call: Call<'_, u64>) -> Result<u64, Id> {
        self.note(Asked::Run, call.node.id);
        match self.0.fails_to_run.load(SeqCst) == call.node.id {
            true => Err(call.node.id),
            false => {
                let inputs = call.inputs.iter().filter_map(|input| input.value());
                Ok(call.node.id + inputs.sum::<u64>())
            }
        }
    }
}
/// The base has no uses, the others read it, and the total reads those.
fn graph(store: &mut Store<'_>) -> Pin {
    const BASE: Id = TOTAL + 1;
    let body = |label| Body::new(label, 1, &[]).unwrap();
    let edge = |id, target| EdgeDecl {
        id,
        target,
        port: 0,
        weight: 1.0,
        body: body("READS"),
    };
    let nodes = (1..=BASE).map(|id| Edit::PutNode(id, body("Sum")));
    let reads = (1..=WIDTH).map(|id| Edit::SetRow(id, vec![edge(id, BASE)]));
    let total = (1..=WIDTH).map(|id| edge(WIDTH + id, id)).collect();
    let mut edits: Vec<_> = nodes.chain(reads).collect();
    edits.push(Edit::SetRow(TOTAL, total));
    commit(store, &[], &edits).unwrap().admit(store).unwrap()
}

#[test]
fn nothing_is_asked_after_the_first_refusal() {
    let mut store = Store::new();
    let tip = graph(&mut store);
    let graph = Graph::open(&store, tip).unwrap();
    let whole = {
        let mut session = Session::new(Logged(Default::default()), &graph, LIMITS).unwrap();
        session.observe(&graph, []).unwrap();
        session.cause(0, TOTAL).unwrap()
    };
    let positions = |asked| (1..=WIDTH).map(move |id| (asked, id));
    for (asked, fails) in positions(Asked::Run).chain(positions(Asked::Select)) {
        for workers in [1, 2, 7] {
            let log = Arc::new(Log::default());
            let place = match asked {
                Asked::Run => &log.fails_to_run,
                _ => &log.fails_to_select,
            };
            place.store(fails, SeqCst);
            let limits = Options { workers, ..LIMITS };
            let mut session = Session::new(Logged(log.clone()), &graph, limits).unwrap();
            let refused = Refusal::Operation {
                node: fails,
                tick: 0,
                error: fails,
            };
            assert_eq!(session.observe(&graph, []).unwrap_err(), refused);
            // Nothing is left of the call.
            assert_eq!(session.ticks(), 0);

            let calls = std::mem::take(&mut *log.calls.lock().unwrap());
            let alike: Vec<Id> = calls
                .iter()
                .filter(|(a, id)| *a == asked && *id <= WIDTH)
                .map(|(_, id)| *id)
                .collect();
            if workers == 1 {
                assert_eq!(calls.last(), Some(&(asked, fails)));
                assert!(alike.iter().copied().eq(1..=fails));
            }
            // Whatever came before it in the order was done.
            let alike: BTreeSet<Id> = alike.into_iter().collect();
            assert!((1..=fails).all(|id| alike.contains(&id)));
            assert!(!calls.contains(&(Asked::Run, TOTAL)));

            // The same call then succeeds, as if nothing had happened.
            place.store(NOBODY, SeqCst);
            session.observe(&graph, []).unwrap();
            assert_eq!(session.cause(0, TOTAL), Some(whole));
        }
    }
}

/// Reads by operations behind the first refusal must not decide what is reported.
#[test]
fn a_bound_on_reads_gives_the_same_answer_with_any_number_of_workers() {
    let mut store = Store::new();
    let tip = graph(&mut store);
    let graph = Graph::open(&store, tip).unwrap();
    let mut kinds = BTreeSet::new();
    for fails in [1, 20, 64, WIDTH] {
        let mut enough = u64::MAX;
        for behind in [0, 1, 2, 20, 64, WIDTH] {
            let reads = enough - behind;
            let mut refused = |workers| {
                let log = Arc::new(Log::default());
                let limits = Options { workers, ..LIMITS };
                let mut session = Session::new(Logged(log.clone()), &graph, limits).unwrap();
                log.fails_to_select.store(fails, SeqCst);
                let mut budget = Budget::UNLIMITED;
                budget.physical.reads = reads;
                session.change_options(|o| o.budget = budget);
                let refused = session.observe(&graph, []).unwrap_err();
                enough = enough.min(session.spent().physical.reads);
                refused
            };
            let alone = refused(1);
            kinds.insert(matches!(alone, Refusal::Budget(..)));
            for workers in [2, 4, 8] {
                for _ in 0..10 {
                    assert_eq!(refused(workers), alone, "{reads} reads, {fails}");
                }
            }
        }
    }
    assert_eq!(kinds.len(), 2, "both refusals must occur");
}

/// For consumers whose callbacks must stop exactly at a failure: not even the
/// cost of a later operation is asked for.
#[test]
fn one_by_one_nothing_is_asked_about_a_later_operation() {
    let mut store = Store::new();
    let tip = graph(&mut store);
    let graph = Graph::open(&store, tip).unwrap();
    let whole = {
        let mut session = Session::new(Logged(Default::default()), &graph, LIMITS).unwrap();
        session.observe(&graph, []).unwrap();
        (session.cause(0, TOTAL), session.spent().logical)
    };
    // More workers are allowed and make no difference.
    for workers in [1, 7] {
        for fails in 1..=WIDTH {
            let log = Arc::new(Log::default());
            log.fails_to_run.store(fails, SeqCst);
            let limits = Options { workers, ..LIMITS };
            let mut session = Session::new(Logged(log.clone()), &graph, limits).unwrap();
            session.change_options(|o| o.schedule = Schedule::OneByOne);
            let refused = session.observe(&graph, []).unwrap_err();
            assert!(matches!(refused, Refusal::Operation { node, .. } if node == fails));

            let calls = std::mem::take(&mut *log.calls.lock().unwrap());
            let each = [Asked::Select, Asked::Waits, Asked::Cost, Asked::Run];
            let expected = (1..=fails).flat_map(|id| each.map(|asked| (asked, id)));
            // The first one finds out that it needs the base, and is asked again.
            let expected = std::iter::once((Asked::Select, 1)).chain(expected);
            let calls = calls.into_iter().filter(|(_, id)| *id <= WIDTH);
            let calls: Vec<_> = calls.collect();
            assert_eq!(calls, expected.collect::<Vec<_>>());

            log.fails_to_run.store(NOBODY, SeqCst);
            session.observe(&graph, []).unwrap();
            assert_eq!((session.cause(0, TOTAL), session.spent().logical), whole);
        }
    }
}
/// Ticks at which nothing changed share one run in both schedules, and both
/// charge the same for them.
#[test]
fn both_schedules_run_and_charge_the_same() {
    const TICKS: usize = 5;
    let mut store = Store::new();
    let tip = graph(&mut store);
    let graph = Graph::open(&store, tip).unwrap();
    let took = |schedule| {
        let log = Arc::new(Log::default());
        let mut session = Session::new(Logged(log.clone()), &graph, LIMITS).unwrap();
        session.change_options(|o| o.evaluation = Evaluation::OnDemand);
        session.change_options(|o| o.schedule = schedule);
        for _ in 0..TICKS {
            session.observe(&graph, []).unwrap();
        }
        session.settle(&graph).unwrap();
        let calls = log.calls.lock().unwrap();
        let ran = calls.iter().filter(|(asked, _)| *asked == Asked::Run);
        let spent = session.spent();
        // How often a row is looked at depends on when its inputs are known.
        (ran.count() as u64, spent.logical, spent.physical.operations)
    };
    let waves = took(Schedule::Waves);
    assert_eq!(waves.0, TOTAL + 1);
    assert_eq!(took(Schedule::OneByOne), waves);
}
