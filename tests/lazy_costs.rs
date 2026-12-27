#![cfg(all(feature = "compute", feature = "sqlite"))]
//! What a restart looks at, in uses, for a graph of twenty layers.
//!
//! ```sh
//! cargo test --release --all-features --test lazy_costs -- --ignored --nocapture
//! ```
use knotrail::{
    compute::{
        Archive, Call, Codec, DeclaredIndex, Dependence, Evaluation, Operations, Options, Session,
    },
    ordered2::{commit, Body, EdgeDecl, Edit, Graph, Occurrence, Outgoing, Store},
    pin, Pin,
};
use std::{
    env, fs, process,
    sync::{
        atomic::{AtomicU64, Ordering::Relaxed},
        Arc,
    },
};

const LAYERS: u64 = 20;
const INPUTS: u64 = 10;
const READS: &str = "READS";
const YESTERDAY: &str = "YESTERDAY";

/// The lowest layer and the highest also read their own past.
struct Sums;
impl Operations for Sums {
    type Value = u64;
    type Error = String;
    fn version(&self) -> Pin {
        [7; 32]
    }
    fn delay(&self, edge: &Outgoing<'_>) -> u64 {
        (edge.record.label == YESTERDAY).into()
    }
    fn dependence(&self, _: &Outgoing<'_>, _: &Occurrence<'_>) -> Dependence {
        Dependence::Value
    }
    fn run(&self, call: Call<'_, u64>) -> Result<u64, String> {
        let read = call.inputs.iter().filter_map(|input| input.value());
        let own = call.observed.copied().unwrap_or(0);
        Ok(read.fold(own, |sum, value| sum.wrapping_add(*value)))
    }
    fn identity(&self, value: &u64) -> Pin {
        pin(&value.to_le_bytes())
    }
}
struct Numbers;
impl Codec for Numbers {
    type Value = u64;
    fn version(&self) -> Pin {
        [1; 32]
    }
    fn encode(&self, value: &u64) -> Vec<u8> {
        value.to_le_bytes().to_vec()
    }
    fn decode(&self, bytes: &[u8]) -> Option<u64> {
        Some(u64::from_le_bytes(bytes.try_into().ok()?))
    }
}
/// Everyone else reads three neighbours in the layer below.
fn layers(width: u64) -> Vec<Edit> {
    let id = |layer: u64, at: u64| 1 + layer * width + at % width;
    let (mut edits, mut next) = (vec![], 0);
    let mut edge = |label, target| {
        next += 1;
        EdgeDecl {
            id: next,
            target,
            port: 0,
            weight: 1.0,
            body: Body::new(label, 1, &[]).unwrap(),
        }
    };
    for layer in 0..LAYERS {
        for at in 0..width {
            let own = id(layer, at);
            edits.push(Edit::PutNode(own, Body::new("SUM", 1, &[]).unwrap()));
            let mut row = vec![];
            if layer > 0 {
                let below = [width - 1, 0, 1].map(|by| id(layer - 1, at + by));
                row.extend(below.map(|target| edge(READS, target)));
            }
            if layer == 0 || layer == LAYERS - 1 {
                row.push(edge(YESTERDAY, own));
            }
            edits.push(Edit::SetRow(own, row));
        }
    }
    edits
}
/// Uses looked at by one step after another.
struct Looked {
    /// Each time that a session was opened again.
    resumed: Vec<u64>,
    /// Each tick after the first, and then what is demanded there.
    ticks: Vec<(u64, u64)>,
}
struct Case {
    width: u64,
    is_indexed: bool,
    /// Whether everything has a result before the second tick.
    is_all_held: bool,
    ticks: u64,
    /// After which ticks the session is saved and opened again.
    restarts: &'static [u64],
}
/// All inputs are observed at the first tick, and from then on the same ten.
/// What lies above those is demanded.
fn looked(case: &Case, input: impl Fn(u64) -> u64) -> Looked {
    let width = case.width;
    let mut store = Store::new();
    let tip = commit(&store, &[], &layers(width)).unwrap();
    let tip = tip.admit(&mut store).unwrap();
    let index = case.is_indexed.then(|| {
        let index = DeclaredIndex::build(&Sums, &Graph::open(&store, tip).unwrap());
        index.unwrap().admit(&mut store).unwrap()
    });
    let graph = Graph::open(&store, tip).unwrap();
    let options = Options {
        evaluation: Evaluation::OnDemand,
        index,
        needs_index: case.is_indexed,
        ..Options::DEFAULT
    };
    static FILES: AtomicU64 = AtomicU64::new(0);
    let number = FILES.fetch_add(1, Relaxed);
    let file = env::temp_dir().join(format!("knotrail-lazy-costs-{}-{number}", process::id()));
    let archive = Arc::new(Archive::open(&file, Numbers, 1 << 36).unwrap());
    let mut session = Session::new(Sums, &graph, options.clone()).unwrap();
    let above = |at: u64| 1 + (LAYERS - 1) * width + at;
    let changed: Vec<u64> = (0..INPUTS).map(input).collect();
    let (mut resumed, mut looked) = (vec![], vec![]);
    for tick in 0..=case.ticks {
        if tick == 0 {
            let all = (1..=width).map(|id| (id, id % 97 + 1));
            session.observe(&graph, all).unwrap();
            if case.is_all_held {
                session.demand(&graph, 0, (0..width).map(above)).unwrap();
            }
        } else {
            let values = changed.iter().map(|at| (1 + at, tick * 13 + at));
            session.observe(&graph, values).unwrap();
            let observed = session.spent().physical.reads;
            let above = changed.iter().map(|at| above(*at));
            session.demand(&graph, tick, above).unwrap();
            looked.push((observed, session.spent().physical.reads));
        }
        if case.restarts.contains(&tick) {
            archive.save("main", &session).unwrap();
            let again = archive.resume("main", Sums, &store, options.clone());
            session = again.unwrap().unwrap();
            resumed.push(session.spent().physical.reads);
        }
    }
    drop((session, archive));
    for end in ["", "-wal", "-shm"] {
        let mut name = file.clone().into_os_string();
        name.push(end);
        _ = fs::remove_file(name);
    }
    Looked {
        resumed,
        ticks: looked,
    }
}
#[test]
fn a_restart_looks_at_no_more_in_a_larger_graph() {
    // Wide enough that what is above two inputs never meets.
    let [small, large] = [1_000, 4_000].map(|width| {
        let case = Case {
            width,
            is_indexed: true,
            is_all_held: false,
            ticks: 3,
            restarts: &[0],
        };
        looked(&case, |n| n * (width / INPUTS))
    });
    assert_eq!((small.resumed, large.resumed), (vec![0], vec![0]));
    assert_eq!(small.ticks, large.ticks);
    assert_eq!(small.ticks[0].0, 0);
}
/// The second tick after everything was observed is a change of everything,
/// also for a session that never stops. Later ones are not.
#[test]
fn a_restart_between_like_ticks_costs_no_more_than_going_on() {
    let [small, large] = [1_000, 4_000].map(|width| {
        let [never, once] = [&[][..], &[6]].map(|restarts| {
            let case = Case {
                width,
                is_indexed: true,
                is_all_held: true,
                ticks: 8,
                restarts,
            };
            looked(&case, |n| n * (width / INPUTS))
        });
        assert_eq!((never.resumed, once.resumed), (vec![], vec![0]));
        assert_eq!(never.ticks[..6], once.ticks[..6]);
        // Opening again never makes a tick look at more.
        for tick in 6..8 {
            assert!(once.ticks[tick].0 <= never.ticks[tick].0);
        }
        [never.ticks[6..].to_vec(), once.ticks[6..].to_vec()]
    });
    assert_eq!(small, large);
}
#[test]
#[ignore = "a measurement, see above"]
fn a_restart_at_large_sizes() {
    let sizes = env::var("SIZES").unwrap_or("100000".into());
    for occurrences in sizes.split(' ').map(|size| size.parse::<u64>().unwrap()) {
        let width = occurrences / LAYERS;
        for is_indexed in [false, true] {
            for restarts in [&[][..], &[0], &[100]] {
                let case = Case {
                    width,
                    is_indexed,
                    is_all_held: true,
                    ticks: 102,
                    restarts,
                };
                let looked = looked(&case, |n| n * 7919 % (width / 4));
                let ticks = [1, 2, 100, 101, 102].map(|tick| (tick, looked.ticks[tick - 1]));
                println!(
                    "{occurrences} occurrences, index {is_indexed}, opened again after {restarts:?}: resume {:?}, ticks {ticks:?}",
                    looked.resumed
                );
            }
        }
    }
}
