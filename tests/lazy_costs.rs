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
    pin, Id, Pin,
};
use std::{env, fs, process, sync::Arc};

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
    resume: u64,
    /// Each tick, and then what is demanded there.
    ticks: Vec<(u64, u64)>,
}
/// Ten inputs change at every tick, and what is above them is demanded.
fn looked(width: u64, is_indexed: bool, ticks: u64, input: impl Fn(u64) -> u64) -> Looked {
    let mut store = Store::new();
    let tip = commit(&store, &[], &layers(width)).unwrap();
    let tip = tip.admit(&mut store).unwrap();
    let index = is_indexed.then(|| {
        let index = DeclaredIndex::build(&Sums, &Graph::open(&store, tip).unwrap());
        index.unwrap().admit(&mut store).unwrap()
    });
    let graph = Graph::open(&store, tip).unwrap();
    let options = Options {
        evaluation: Evaluation::OnDemand,
        index,
        needs_index: is_indexed,
        ..Options::DEFAULT
    };
    let file = env::temp_dir().join(format!(
        "knotrail-lazy-costs-{}-{width}-{is_indexed}",
        process::id()
    ));
    let archive = Arc::new(Archive::open(&file, Numbers, 1 << 20).unwrap());
    let mut session = Session::new(Sums, &graph, options.clone()).unwrap();
    let all = (1..=width).map(|id| (id, id % 97 + 1));
    session.observe(&graph, all).unwrap();
    archive.save("main", &session).unwrap();
    let mut session = archive.resume("main", Sums, &store, options);
    let session = session.as_mut().unwrap().as_mut().unwrap();
    let resume = session.spent().physical.reads;
    let mut looked = vec![];
    let changed: Vec<u64> = (0..INPUTS).map(input).collect();
    for tick in 1..=ticks {
        let values = changed.iter().map(|at| (1 + at, tick * 13 + at));
        session.observe(&graph, values).unwrap();
        let observed = session.spent().physical.reads;
        let above = changed.iter().map(|at| 1 + (LAYERS - 1) * width + at);
        let above: Vec<Id> = above.collect();
        session.demand(&graph, tick, above).unwrap();
        looked.push((observed, session.spent().physical.reads));
    }
    drop(archive);
    for end in ["", "-wal", "-shm"] {
        let mut name = file.clone().into_os_string();
        name.push(end);
        _ = fs::remove_file(name);
    }
    Looked {
        resume,
        ticks: looked,
    }
}
#[test]
fn a_restart_looks_at_no_more_in_a_larger_graph() {
    // Wide enough that what is above two inputs never meets.
    let [small, large] = [1_000, 4_000].map(|width| {
        let apart = width / INPUTS;
        looked(width, true, 3, |n| n * apart)
    });
    assert_eq!((small.resume, large.resume), (0, 0));
    assert_eq!(small.ticks, large.ticks);
    assert_eq!(small.ticks[0].0, 0);
}
#[test]
#[ignore = "a measurement, see above"]
fn a_restart_at_large_sizes() {
    let sizes = env::var("SIZES").unwrap_or("100000 1000000".into());
    for occurrences in sizes.split(' ').map(|size| size.parse::<u64>().unwrap()) {
        let width = occurrences / LAYERS;
        for is_indexed in [false, true] {
            let looked = looked(width, is_indexed, 100, |n| n * 7919 % (width / 4));
            println!(
                "{occurrences} occurrences, index {is_indexed}: resume {}, first tick and demand {:?}, second {:?}, hundredth {:?}",
                looked.resume, looked.ticks[0], looked.ticks[1], looked.ticks[99]
            );
        }
    }
}
