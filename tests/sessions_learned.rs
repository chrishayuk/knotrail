#![cfg(all(feature = "compute", feature = "sqlite"))]
//! Graphs that an evolution learned, after a restart that has to learn them again.
#[path = "saved/scratch.rs"]
mod scratch;
#[path = "saved/shelf.rs"]
mod shelf;

use knotrail::{compute::*, ordered2::*, pin, Id, Pin};
use rusqlite::Connection;
use scratch::Scratch;
use shelf::Shelf;

const NAME: &str = "main";
const ROOMY: u64 = 1 << 24;
const LATER: &str = "LATER";
const NEW: Id = 10;
const MANY: Options = Options {
    operations: 1 << 20,
    workers: 1,
    remembered: 1 << 12,
    ..Options::DEFAULT
};
struct Numbers;
impl Codec for Numbers {
    type Value = u64;
    fn version(&self) -> Pin {
        [3; 32]
    }
    fn encode(&self, value: &u64) -> Vec<u8> {
        value.to_le_bytes().to_vec()
    }
    fn decode(&self, bytes: &[u8]) -> Option<u64> {
        Some(u64::from_le_bytes(bytes.try_into().ok()?))
    }
}
fn node(id: Id) -> Edit {
    Edit::PutNode(id, Body::new("Count", 1, &[]).unwrap())
}
fn reads(id: Id, target: Id, label: &str) -> Edit {
    let decl = EdgeDecl {
        id,
        target,
        port: 0,
        weight: 1.0,
        body: Body::new(label, 1, &[]).unwrap(),
    };
    Edit::SetRow(id, vec![decl])
}
/// Counts ticks, and adds an occurrence at each.
struct Growing;
impl Operations for Growing {
    type Value = u64;
    type Error = ();
    fn version(&self) -> Pin {
        [3; 32]
    }
    fn delay(&self, edge: &Outgoing<'_>) -> u64 {
        u64::from(edge.record.label == LATER)
    }
    fn run(&self, call: Call<'_, u64>) -> Result<u64, ()> {
        Ok(1 + call.inputs.iter().filter_map(|i| i.value()).sum::<u64>())
    }
    fn identity(&self, value: &u64) -> Pin {
        pin(&value.to_le_bytes())
    }
}
impl Evolve for Growing {
    fn is_editor(&self, node: &Occurrence<'_>) -> bool {
        node.id == 1
    }
    fn edits(&self, _: &Occurrence<'_>, tick: &u64) -> Vec<Edit> {
        let id = NEW + tick;
        let mut edits = vec![node(id), reads(id, 1, "READS")];
        // One in three goes again later.
        if tick.is_multiple_of(3) {
            edits.extend([Edit::SetRow(id - 2, vec![]), Edit::RemoveNode(id - 2)]);
        }
        edits
    }
}
fn begin(store: &mut Store<'_>, edits: &[Edit]) -> Pin {
    commit(store, &[], edits).unwrap().admit(store).unwrap()
}
#[test]
fn deriving_a_learned_graph_again_reads_what_its_tick_changed() {
    const TICKS: u64 = 300;
    let mut store = Store::new();
    let first = begin(&mut store, &[node(1), reads(1, 1, LATER)]);
    let graph = Graph::open(&store, first).unwrap();
    let mut before = Evolution::new(Growing, &graph, MANY).unwrap();
    let mut learned = 0;
    for _ in 0..TICKS {
        before.observe(&mut store, []).unwrap();
        learned += before.session().spent().physical.reads;
    }
    let scratch = Scratch::new();
    let file = scratch.0.join("graph");
    let shelf = Shelf::open(&file, Numbers, ROOMY);
    shelf.save_evolution(NAME, &store, &mut before).unwrap();
    // With this row it takes what it learned from the repository.
    let db = Connection::open(&file).unwrap();
    let lost = db.execute("DELETE FROM knotrail_tick WHERE tick=1", []);
    assert_eq!(lost.unwrap(), 1);

    let after = shelf.resume_evolution(NAME, Growing, &mut store, MANY);
    let mut after = after.unwrap().unwrap();
    let resumed = after.session().spent().physical.reads;
    after.settle(&store).unwrap();
    let (before, after) = (before.session(), after.session());
    assert_eq!(before.revision(), after.revision());
    for tick in 0..TICKS {
        assert_eq!(before.revision_at(tick), after.revision_at(tick));
        for id in 1..=NEW + TICKS {
            assert_eq!(before.value(tick, id), after.value(tick, id));
            assert_eq!(before.provenance(tick, id), after.provenance(tick, id));
        }
    }
    // Learning also looks at everyone who reads what a tick changed. Comparing each
    // graph with the first one, and not the last, would take many times more.
    println!("{resumed} reads, {learned} at first");
    assert!(resumed > TICKS, "nothing was learned again");
    assert!(
        3 * resumed <= learned,
        "{resumed} reads, {learned} at first"
    );
}
/// The number of its operation is what the first occurrence observes. One adds an
/// occurrence that reads nothing, and two removes it.
struct Switching;
impl Operations for Switching {
    type Value = u64;
    type Error = ();
    fn version(&self) -> Pin {
        [4; 32]
    }
    fn run(&self, call: Call<'_, u64>) -> Result<u64, ()> {
        Ok(call.observed.copied().unwrap_or(0))
    }
    fn identity(&self, value: &u64) -> Pin {
        pin(&value.to_le_bytes())
    }
}
impl Evolve for Switching {
    fn is_editor(&self, node: &Occurrence<'_>) -> bool {
        node.id == 1
    }
    fn edits(&self, _: &Occurrence<'_>, value: &u64) -> Vec<Edit> {
        match value {
            1 => vec![node(NEW)],
            2 => vec![Edit::RemoveNode(NEW)],
            _ => vec![],
        }
    }
}
/// The last tick removed an occurrence from the graph of the tick to come. After a
/// restart that is taken back, so the next tick has it and must compute it.
#[test]
fn what_was_removed_for_the_next_tick_can_come_back_after_a_restart() {
    let on_demand = Options {
        evaluation: Evaluation::OnDemand,
        ..MANY
    };
    for (room, lost) in [
        (ROOMY, ""),
        (0, ""),
        (ROOMY, "DELETE FROM knotrail_tick WHERE tick=1"),
    ] {
        let mut store = Store::new();
        let first = begin(&mut store, &[node(1)]);
        let graph = Graph::open(&store, first).unwrap();
        let mut before = Evolution::new(Switching, &graph, on_demand.clone()).unwrap();
        for value in [1, 0, 2] {
            before.observe(&mut store, [(1, value)]).unwrap();
        }
        let scratch = Scratch::new();
        let file = scratch.0.join("graph");
        let shelf = Shelf::open(&file, Numbers, room);
        shelf.save_evolution(NAME, &store, &mut before).unwrap();
        Connection::open(&file)
            .unwrap()
            .execute_batch(lost)
            .unwrap();
        let resumed = shelf.resume_evolution(NAME, Switching, &mut store, on_demand.clone());
        let mut after = resumed.unwrap().unwrap();
        after.intervene(&mut store, 2, 1, Some(0)).unwrap();
        after.observe(&mut store, []).unwrap();
        after.demand(&store, 3, [NEW]).unwrap();
        assert_eq!(after.session().value(3, NEW), Some(&0), "{room} {lost}");
    }
}
