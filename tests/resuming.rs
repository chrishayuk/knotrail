#![cfg(all(feature = "compute", feature = "sqlite"))]
//! What going on costs after a restart, and that nothing is lost by it.
mod saved;

use knotrail::{
    compute::{Call, Evolution, Evolve, Operations, Options, Session},
    ordered2::{commit, Body, EdgeDecl, Edit, Graph, Occurrence, Outgoing, Store},
    snapshot::{pin, Id, Pin},
};
use rusqlite::types::Value;
use saved::*;

/// Results that hold, by whether the file has them as in use.
fn in_use(file: &File, s: &Session<Sums>) -> Vec<bool> {
    let used = file.rows("SELECT cause FROM compute_result WHERE used>0");
    let is_used = |cause: &Value| used.iter().any(|row| row[0] == *cause);
    live(s).iter().map(is_used).collect()
}

#[test]
fn a_save_after_a_restart_writes_only_what_is_new() {
    let mut store = Store::new();
    let tip = graph(&mut store);
    let g = Graph::open(&store, tip).unwrap();
    let file = File::new();
    let before = observed(&g, 0..12);
    file.open(ROOMY).save(NAME, &before).unwrap();

    let archive = file.open(ROOMY);
    let mut s = resume(&archive, &store);
    s.settle(&g).unwrap();
    s.observe(&g, [(1, 5)]).unwrap();
    file.run("CREATE TABLE writes(what TEXT) STRICT");
    for event in ["INSERT", "UPDATE", "DELETE"] {
        file.run(&format!(
            "CREATE TRIGGER noted_{event} AFTER {event} ON compute_result
             BEGIN INSERT INTO writes VALUES('{event}'); END"
        ));
    }
    archive.save(NAME, &s).unwrap();
    let writes = file.rows("SELECT what,count(*) FROM writes GROUP BY what");
    let new = vec![Value::Text("INSERT".into()), Value::Integer(NODES as i64)];
    assert_eq!(writes, [new]);
    assert_eq!(reruns(&file, &store, &g, ROOMY), 0);
}
/// Results that were replaced are the first to go, until they hold again.
#[test]
fn what_holds_again_after_a_restart_is_in_use_again() {
    let mut store = Store::new();
    let tip = graph(&mut store);
    let g = Graph::open(&store, tip).unwrap();
    let file = File::new();
    let mut before = observed(&g, [1, 2, 3]);
    let archive = file.open(ROOMY);
    archive.save(NAME, &before).unwrap();
    let first = live(&before);
    before.intervene(&g, 0, 1, Some(99)).unwrap();
    archive.save(NAME, &before).unwrap();
    assert_ne!(live(&before), first);

    let archive = file.open(ROOMY);
    let mut s = resume(&archive, &store);
    s.settle(&g).unwrap();
    s.intervene(&g, 0, 1, None).unwrap();
    assert_eq!(live(&s), first);
    assert!(in_use(&file, &s).contains(&false));
    archive.save(NAME, &s).unwrap();
    assert!(!in_use(&file, &s).contains(&false));
}
/// Being in one archive says nothing about another.
#[test]
fn what_was_read_from_one_archive_is_saved_in_another() {
    let mut store = Store::new();
    let tip = graph(&mut store);
    let g = Graph::open(&store, tip).unwrap();
    let (one, two) = (File::new(), File::new());
    one.open(ROOMY)
        .save(NAME, &observed(&g, [1, 2, 3]))
        .unwrap();

    let (from, to) = (one.open(ROOMY), two.open(ROOMY));
    let mut s = resume(&from, &store);
    s.demand(&g, 0, [1]).unwrap();
    to.save(NAME, &s).unwrap();
    // The rest is read only now, when the other file is the one saved to.
    s.settle(&g).unwrap();
    to.save(NAME, &s).unwrap();
    assert_eq!(reruns(&two, &store, &g, ROOMY), 0);
    // Another name there shares all of it.
    let shared = two.causes();
    to.save(OTHER, &s).unwrap();
    assert_eq!(two.causes(), shared);
}

const MANY: Options = Options {
    operations: 1 << 20,
    ..LIMITS
};
/// Counts ticks, and adds an occurrence at each.
struct Growing;
const LATER: &str = "LATER";
const NEW: Id = 10;
impl Operations for Growing {
    type Value = u64;
    type Error = ();
    fn version(&self) -> Pin {
        [3; 32]
    }
    fn delay(&self, edge: &Outgoing<'_>) -> u64 {
        (edge.record.label == LATER).into()
    }
    fn run(&self, call: Call<'_, u64>) -> Result<u64, ()> {
        Ok(1 + call.inputs.iter().filter_map(|i| i.value()).sum::<u64>())
    }
    fn identity(&self, value: &u64) -> Pin {
        pin(&value.to_le_bytes())
    }
}
fn reads(id: Id, target: Id, label: &str) -> EdgeDecl {
    EdgeDecl {
        id,
        target,
        port: 0,
        weight: 1.0,
        body: Body::new(label, 1, &[]).unwrap(),
    }
}
impl Evolve for Growing {
    fn is_editor(&self, node: &Occurrence<'_>) -> bool {
        node.id == 1
    }
    fn edits(&self, _: &Occurrence<'_>, tick: &u64) -> Vec<Edit> {
        let id = NEW + tick;
        let mut edits = vec![
            Edit::PutNode(id, Body::new("Count", 1, &[]).unwrap()),
            Edit::SetRow(id, vec![reads(id, 1, "READS")]),
        ];
        // One in three goes again later.
        if tick.is_multiple_of(3) {
            edits.push(Edit::SetRow(id - 2, vec![]));
            edits.push(Edit::RemoveNode(id - 2));
        }
        edits
    }
}
/// Uses read while learning for so many ticks, and when resuming after that.
/// Compares all of it with what was saved.
fn learned_and_resumed(ticks: u64) -> (u64, u64) {
    let mut store = Store::new();
    let first = [
        Edit::PutNode(1, Body::new("Count", 1, &[]).unwrap()),
        Edit::SetRow(1, vec![reads(1, 1, LATER)]),
    ];
    let first = commit(&store, &[], &first).unwrap();
    let first = first.admit(&mut store).unwrap();
    let graph = Graph::open(&store, first).unwrap();
    let mut before = Evolution::new(Growing, &graph, MANY).unwrap();
    let mut learned = 0;
    for _ in 0..ticks {
        before.observe(&mut store, []).unwrap();
        learned += before.session().spent().physical.reads;
    }
    let file = File::new();
    file.open(ROOMY).save_evolution(NAME, &before).unwrap();

    let after = file
        .open(ROOMY)
        .resume_evolution(NAME, Growing, &mut store, MANY);
    let (mut after, _) = after.unwrap().unwrap();
    let reads = after.session().spent().physical.reads;
    after.settle(&store).unwrap();
    let (before, after) = (before.session(), after.session());
    assert_eq!(before.revision(), after.revision());
    for tick in 0..ticks {
        assert_eq!(before.revision_at(tick), after.revision_at(tick));
        for id in 1..=NEW + ticks {
            assert_eq!(before.value(tick, id), after.value(tick, id));
            assert_eq!(before.provenance(tick, id), after.provenance(tick, id));
        }
    }
    (learned, reads)
}
#[test]
fn deriving_a_learned_graph_again_reads_what_its_tick_changed() {
    // Learning also looks at everyone who reads what a tick changed. Comparing
    // each graph with the first one, and not the last, would take 72,155 reads.
    let (learned, resumed) = learned_and_resumed(300);
    assert!(
        3 * resumed <= learned,
        "{resumed} reads, {learned} at first"
    );
}
