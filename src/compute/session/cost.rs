//! What the first calls after resuming cost, by counting. A graph consists of
//! many equal parts, and each call here concerns one of them.
use super::{super::*, Session};
use crate::{
    compute::{
        bases::Looked,
        evidence::{Evidence, Tick},
        log::tables::Parents,
        memo::Recall,
        memo::Recalled,
    },
    ordered2::{
        commit,
        outside::{Outside, Source},
        store::Objects,
        Body, EdgeDecl, Edit, Graph, Occurrence, Outgoing, Store,
    },
    Error, Id, Pin,
};
use std::sync::{
    atomic::{AtomicU64, Ordering::Relaxed},
    Arc,
};

/// A row of operations that each read the one before. The last also reads
/// itself one tick ago.
const PART: u64 = 10;
const TICKS: u64 = 3;

#[derive(Clone, Default)]
struct Counted(Arc<AtomicU64>);
impl Counted {
    fn add(&self) {
        self.0.fetch_add(1, Relaxed);
    }
    fn take(&self) -> u64 {
        self.0.swap(0, Relaxed)
    }
}
#[derive(Clone, Default)]
struct Sums {
    calls: Counted,
}
impl Operations for Sums {
    type Value = u64;
    type Error = ();
    fn version(&self) -> Pin {
        [3; 32]
    }
    fn identity(&self, value: &u64) -> Pin {
        crate::pin(&value.to_le_bytes())
    }
    fn delay(&self, edge: &Outgoing<'_>) -> u64 {
        u64::from(edge.record.label == "EARLIER")
    }
    fn topics(&self, _: &Occurrence<'_>, _: &[Outgoing<'_>]) -> Vec<Topic> {
        self.calls.add();
        vec![]
    }
    fn run(&self, call: Call<'_, u64>) -> Result<u64, ()> {
        self.calls.add();
        let inputs = call.inputs.iter().filter_map(|input| input.value());
        Ok(call.observed.unwrap_or(&call.node.id) + inputs.sum::<u64>())
    }
}
/// Another store, of which each object is read once.
struct Counting(Arc<Store<'static>>, Counted);
impl Source for Counting {
    fn length(&self, id: &Pin) -> Result<Option<usize>, Error> {
        Ok(self.0.find(id)?.map(|body| body.len()))
    }
    fn read(&self, id: &Pin) -> Result<Option<Vec<u8>>, Error> {
        let body = self.0.find(id)?.map(<[u8]>::to_vec);
        self.1.add();
        Ok(body)
    }
    fn size(&self) -> (usize, usize) {
        (0, 0)
    }
    fn hold_directories(&self, _: Option<usize>) {}
}
struct NoResults;
impl Recall<u64> for NoResults {
    fn refuted(&self) -> Option<Pin> {
        None
    }
    fn look_at(&self, _: &[Pin], _: Parents<'_>) -> Looked {
        Looked::default()
    }
    fn recall(&self, _: Option<Pin>, _: &Pin) -> Recalled<u64> {
        Recalled::Nothing
    }
}
fn graph(occurrences: u64) -> Vec<Edit> {
    let body = |name| Body::new(name, 1, &[]).unwrap();
    let reads = |id: Id, slot: u64, name| EdgeDecl {
        id: 2 * id + slot,
        target: id - 1 + slot,
        port: 0,
        weight: 1.0,
        body: body(name),
    };
    let row = |id: Id| match id % PART {
        1 => None,
        0 => Some(Edit::SetRow(
            id,
            vec![reads(id, 0, "NOW"), reads(id, 1, "EARLIER")],
        )),
        _ => Some(Edit::SetRow(id, vec![reads(id, 0, "NOW")])),
    };
    let nodes = (1..=occurrences).map(|id| Edit::PutNode(id, body("SUM")));
    nodes.chain((1..=occurrences).filter_map(row)).collect()
}
/// What one call took.
#[derive(Debug, PartialEq)]
struct Cost {
    step: &'static str,
    /// Uses looked at.
    uses: u64,
    /// Calls of the consumer that name an occurrence.
    calls: u64,
    /// Everything that the session holds for a single occurrence.
    entries: usize,
}
fn entries(session: &Session<Sums>) -> usize {
    let state = &session.state;
    let base = state.base.as_ref().map_or(0, |base| base.entries());
    let results = state.results.values().count();
    state.stale.entries() + results + state.delays.readers.len() + base
}
/// Objects read by each step, and the rest.
fn costs(occurrences: u64) -> (Vec<u64>, Vec<Cost>) {
    let mut whole = Store::new();
    let tip = commit(&whole, &[], &graph(occurrences)).unwrap();
    let tip = tip.admit(&mut whole).unwrap();
    let index = DeclaredIndex::build(&Sums::default(), &Graph::open(&whole, tip).unwrap());
    let index = index.unwrap().admit(&mut whole).unwrap();
    let (read, ops) = (Counted::default(), Sums::default());
    let mut store = Store::new();
    store.read_from(Outside::new(Counting(Arc::new(whole), read.clone())));
    let mut evidence = Evidence::default();
    (0..TICKS).for_each(|_| evidence.push(Tick::from_iter([])));
    let options = Options {
        index: Some(index),
        needs_index: true,
        evaluation: Evaluation::OnDemand,
        ..Options::DEFAULT
    };
    let graph = Graph::open(&store, tip).unwrap();
    let (mut objects, mut costs) = (vec![], vec![]);
    let mut note = |step, session: &Session<Sums>| {
        objects.push(read.take());
        costs.push(Cost {
            step,
            uses: session.spent().physical.reads,
            calls: ops.calls.take(),
            entries: entries(session),
        });
    };
    let saved = Arc::new(NoResults);
    let mut session = Session::resume(ops.clone(), &graph, options, evidence, Some(saved)).unwrap();
    note("resume", &session);
    // The end of one part in the middle.
    let last = occurrences / 2 / PART * PART;
    session.demand(&graph, TICKS - 1, [last]).unwrap();
    note("first demand", &session);
    session.observe(&graph, [(last - PART + 1, 7)]).unwrap();
    note("first tick", &session);
    session.demand(&graph, TICKS, [last]).unwrap();
    note("demand", &session);
    session
        .intervene(&graph, 1, last - PART + 1, Some(9))
        .unwrap();
    note("first correction", &session);
    session.demand(&graph, TICKS, [last]).unwrap();
    note("demand again", &session);
    (objects, costs)
}
#[test]
fn the_first_calls_cost_what_they_concern() {
    let (few, small) = costs(1_000);
    let (many, large) = costs(100_000);
    println!("objects at 1,000: {few:?}, at 100,000: {many:?}");
    small.iter().for_each(|cost| println!("{cost:?}"));
    assert_eq!(small, large);
    assert_eq!((small[0].calls, small[0].entries), (0, 0));
    // One part at each tick.
    assert!(small.iter().all(|cost| cost.entries < 20 * PART as usize));
    // A tree of a hundred times as many has a level or two more.
    for (few, many) in few.iter().zip(&many) {
        assert!(*many <= few + 12, "{few} {many}");
    }
}
