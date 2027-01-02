#![cfg(feature = "compute")]
//! A result's identity is worked out only when something asks for it (#164): a reader that
//! depends on the value alone, a save, a checkpoint or a comparison. A chain read by history
//! asks for none but those of its observations, and gives the same values.
use knotrail::{compute::*, ordered2::*, Id, Pin};
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

const STEPS: u64 = 6;
const TICKS: u64 = 20;
const INPUT: Id = 1;
const LAST: Id = INPUT + STEPS;

struct Chain {
    dependence: Dependence,
    asked: AtomicU64,
}
impl Operations for Chain {
    type Value = Vec<u64>;
    type Error = String;
    fn version(&self) -> Pin {
        [3; 32]
    }
    fn identity(&self, row: &Vec<u64>) -> Pin {
        self.asked.fetch_add(1, Relaxed);
        let bytes: Vec<u8> = row.iter().flat_map(|v| v.to_le_bytes()).collect();
        knotrail::pin(&bytes)
    }
    fn dependence(&self, _: &Outgoing<'_>, _: &Occurrence<'_>) -> Dependence {
        self.dependence
    }
    fn size(&self, row: &Vec<u64>) -> usize {
        row.len() * 8
    }
    fn run(&self, call: Call<'_, Vec<u64>>) -> Result<Vec<u64>, String> {
        if call.node.id == INPUT {
            return Ok(call.observed.ok_or("nothing observed")?.clone());
        }
        let read = call.inputs[0].value().ok_or("no input")?;
        Ok(read
            .iter()
            .map(|v| v.wrapping_mul(31).wrapping_add(call.node.id))
            .collect())
    }
}
fn chain(store: &mut Store) -> Pin {
    let body = |label| Body::new(label, 1, &[]).unwrap();
    let mut edits = vec![
        Edit::PutNode(INPUT, body("INPUT")),
        Edit::SetRow(INPUT, vec![]),
    ];
    for node in INPUT + 1..=LAST {
        edits.push(Edit::PutNode(node, body("STEP")));
        let reads = EdgeDecl {
            id: node,
            target: node - 1,
            port: 0,
            weight: 1.,
            body: body("READS"),
        };
        edits.push(Edit::SetRow(node, vec![reads]));
    }
    commit(store, &[], &edits).unwrap().admit(store).unwrap()
}
fn observed(tick: u64) -> Vec<u64> {
    (0..50).map(|i| i * 7 + tick).collect()
}
/// What a loop makes of one input.
fn by_loop(tick: u64) -> Vec<u64> {
    let mut row = observed(tick);
    for node in INPUT + 1..=LAST {
        row = row
            .iter()
            .map(|v| v.wrapping_mul(31).wrapping_add(node))
            .collect();
    }
    row
}
/// The last value of every tick, and how many identities were asked for.
fn run(dependence: Dependence) -> (Vec<Vec<u64>>, u64) {
    let mut store = Store::new();
    let pin = chain(&mut store);
    let graph = Graph::open(&store, pin).unwrap();
    let ops = Chain {
        dependence,
        asked: AtomicU64::new(0),
    };
    let options = Options {
        workers: 1,
        ..Options::DEFAULT
    };
    let mut session = Session::new(ops, &graph, options).unwrap();
    for tick in 0..TICKS {
        session.observe(&graph, [(INPUT, observed(tick))]).unwrap();
    }
    let last = (0..TICKS)
        .map(|tick| session.value(tick, LAST).unwrap().clone())
        .collect();
    (last, session.operations().asked.load(Relaxed))
}
#[test]
fn a_chain_read_by_history_asks_only_for_what_it_observed() {
    let (values, asked) = run(Dependence::History);
    assert_eq!(values, (0..TICKS).map(by_loop).collect::<Vec<_>>());
    // Each observation is part of the cause of what observed it. Nothing else is asked.
    assert_eq!(asked, TICKS);
}
#[test]
fn a_chain_read_by_value_asks_for_every_result_it_reads() {
    let (values, asked) = run(Dependence::Value);
    assert_eq!(values, (0..TICKS).map(by_loop).collect::<Vec<_>>());
    // Every reader depends on the identity of what it read.
    assert!(asked >= TICKS * STEPS, "{asked}");
}
