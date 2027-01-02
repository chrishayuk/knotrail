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
fn ops(dependence: Dependence) -> Chain {
    Chain {
        dependence,
        asked: AtomicU64::new(0),
    }
}
const OPTIONS: Options = Options {
    workers: 1,
    ..Options::DEFAULT
};
/// The last value of every tick, and how many identities were asked for.
fn run(dependence: Dependence, stops_early: bool) -> (Vec<Vec<u64>>, u64) {
    let mut store = Store::new();
    let pin = chain(&mut store);
    let graph = Graph::open(&store, pin).unwrap();
    let mut session = Session::new(ops(dependence), &graph, OPTIONS).unwrap();
    if stops_early {
        assert!(session.skip_provenance(&graph).unwrap());
    }
    for tick in 0..TICKS {
        session.observe(&graph, [(INPUT, observed(tick))]).unwrap();
    }
    let last = (0..TICKS)
        .map(|tick| session.value(tick, LAST).unwrap().clone())
        .collect();
    (last, session.operations().asked.load(Relaxed))
}
fn expected() -> Vec<Vec<u64>> {
    (0..TICKS).map(by_loop).collect()
}
#[test]
fn a_chain_read_by_history_asks_only_for_what_it_observed() {
    let (values, asked) = run(Dependence::History, false);
    assert_eq!(values, expected());
    // Each observation is part of the cause of what observed it. Nothing else is asked.
    assert_eq!(asked, TICKS);
}
#[test]
fn a_chain_read_by_value_asks_for_every_result_it_reads() {
    let (values, asked) = run(Dependence::Value, false);
    assert_eq!(values, expected());
    // Every reader depends on the identity of what it read, and so does what observed:
    // all but the last result of each tick, and each observation.
    assert_eq!(asked, TICKS * (STEPS + 1));
}
/// Stopping where values stay the same compares by identity only what it cannot tell
/// apart otherwise.
#[test]
fn a_chain_that_stops_early_asks_for_no_more() {
    // Besides what is asked without stopping early, one more for each tick: whether the
    // end of the chain, which nobody reads or traces, changed. Before #164 it was every
    // result and observation, 160, by history too.
    for (dependence, most) in [
        (Dependence::History, 2 * TICKS),
        (Dependence::Value, TICKS * (STEPS + 2)),
    ] {
        let (values, asked) = run(dependence, true);
        assert_eq!(values, expected());
        assert_eq!(asked, most, "{dependence:?}");
    }
}
#[cfg(feature = "sqlite")]
#[path = "saved/shelf.rs"]
mod shelf;
#[cfg(feature = "sqlite")]
mod saved {
    use super::*;
    use knotrail::compute::Codec;
    use shelf::Shelf;

    struct Words;
    impl Codec for Words {
        type Value = Vec<u64>;
        fn version(&self) -> Pin {
            [4; 32]
        }
        fn encode(&self, row: &Vec<u64>) -> Vec<u8> {
            row.iter().flat_map(|v| v.to_le_bytes()).collect()
        }
        fn decode(&self, bytes: &[u8]) -> Option<Vec<u64>> {
            let (words, rest) = bytes.as_chunks::<8>();
            let words = words.iter().map(|word| u64::from_le_bytes(*word));
            rest.is_empty().then(|| words.collect())
        }
    }
    /// A save works out the identities of what it writes, once each, and what it wrote is
    /// read back and used as it was.
    #[test]
    fn a_save_asks_once_for_each_result_it_writes() {
        let mut store = Store::new();
        let pin = chain(&mut store);
        let graph = Graph::open(&store, pin).unwrap();
        let mut session = Session::new(ops(Dependence::History), &graph, OPTIONS).unwrap();
        for tick in 0..TICKS {
            session.observe(&graph, [(INPUT, observed(tick))]).unwrap();
        }
        let asked = |session: &Session<Chain>| session.operations().asked.load(Relaxed);
        assert_eq!(asked(&session), TICKS);
        let dir = std::env::temp_dir().join(format!("knotrail-identities-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let shelf = Shelf::open(&dir.join("graph"), Words, 1 << 24);
        // Every result of every tick once, besides the observations asked before.
        let results = TICKS * (STEPS + 1);
        shelf.save("main", &store, &mut session).unwrap();
        assert_eq!(asked(&session), TICKS + results);
        shelf.save("main", &store, &mut session).unwrap();
        assert_eq!(asked(&session), TICKS + results);
        let resumed = shelf.resume("main", ops(Dependence::History), &store, OPTIONS);
        let mut resumed = resumed.unwrap().unwrap();
        resumed.settle(&graph).unwrap();
        let last = (0..TICKS).map(|tick| resumed.value(tick, LAST).unwrap().clone());
        let last: Vec<_> = last.collect();
        assert_eq!(last, expected());
        // Nothing runs again, and each result read back is checked against its identity.
        assert_eq!(resumed.spent().physical.operations, 0);
        assert_eq!(asked(&resumed), results);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
