#![cfg(all(feature = "compute", feature = "sqlite"))]
//! What an earlier release saved continues, with every result that it stored.
//!
//! To add a release, copy this file and its two files in `tests/data` into a
//! checkout of its tag. Run the ignored test there, with KNOTRAIL_WRITE_SAVED
//! naming a directory. Use what that release has: v0.7.7 knows `Limits` with
//! the first three fields, and no `Options`.
use knotrail::{
    compute::{Archive, Call, Codec, Evolution, Evolve, Operations, Options, Session},
    ordered2::{commit, Body, EdgeDecl, Edit, Graph, Occurrence, Outgoing, Store},
    snapshot::{pin, Id, Pin},
};
use std::{env, fmt::Write, fs, path::Path, process, sync::Arc};

const LIMITS: Options = Options {
    operations: 1 << 20,
    workers: 1,
    remembered: 1 << 20,
    ..Options::DEFAULT
};
const GIVEN: Id = 1;
const TOTAL: Id = 2;
const LEARN: Id = 3;
const TICKS: u64 = 6;
const NAMES: [&str; 2] = ["session", "evolution"];
const OUT: &str = "KNOTRAIL_WRITE_SAVED";
const DATABASE: &str = "saved-0.7.7.db";
const RESULTS: &str = "saved-0.7.7.txt";

/// Adds what it reads, and its own total of one tick ago. The third occurrence
/// adds a reader of the total whenever the total can be divided by five.
struct Totals;
impl Operations for Totals {
    type Value = u64;
    type Error = String;
    fn version(&self) -> Pin {
        [9; 32]
    }
    fn delay(&self, edge: &Outgoing<'_>) -> u64 {
        u64::from(edge.record.label == "Before")
    }
    fn identity(&self, value: &u64) -> Pin {
        pin(&value.to_le_bytes())
    }
    fn run(&self, call: Call<'_, u64>) -> Result<u64, String> {
        let read: u64 = call.inputs.iter().filter_map(|input| input.value()).sum();
        Ok(read + call.observed.copied().unwrap_or(0))
    }
}
impl Evolve for Totals {
    fn is_editor(&self, node: &Occurrence<'_>) -> bool {
        node.id == LEARN
    }
    fn edits(&self, _: &Occurrence<'_>, total: &u64) -> Vec<Edit> {
        let id = 100 + total;
        match total % 5 {
            0 => vec![
                Edit::PutNode(id, body("Copy")),
                Edit::SetRow(id, vec![read(id, TOTAL, "Reads")]),
            ],
            _ => vec![],
        }
    }
}
struct Bytes;
impl Codec for Bytes {
    type Value = u64;
    fn encode(&self, value: &u64) -> Vec<u8> {
        value.to_le_bytes().to_vec()
    }
    fn decode(&self, bytes: &[u8]) -> Option<u64> {
        Some(u64::from_le_bytes(bytes.try_into().ok()?))
    }
}
fn body(label: &str) -> Body {
    Body::new(label, 1, &[]).unwrap()
}
fn read(id: Id, target: Id, label: &str) -> EdgeDecl {
    EdgeDecl {
        id,
        target,
        port: 0,
        weight: 1.0,
        body: body(label),
    }
}
fn graph(store: &mut Store<'_>) -> Pin {
    let edits = [
        Edit::PutNode(GIVEN, body("Given")),
        Edit::PutNode(TOTAL, body("Total")),
        Edit::PutNode(LEARN, body("Learn")),
        Edit::SetRow(
            TOTAL,
            vec![read(1, GIVEN, "Reads"), read(2, TOTAL, "Before")],
        ),
        Edit::SetRow(LEARN, vec![read(3, TOTAL, "Reads")]),
    ];
    commit(store, &[], &edits).unwrap().admit(store).unwrap()
}
/// Observations, a replacement and a withdrawal.
fn session(graph: &Graph<'_>) -> Session<Totals> {
    let mut session = Session::new(Totals, graph, LIMITS).unwrap();
    for tick in 0..TICKS {
        session.observe(graph, [(GIVEN, tick + 1)]).unwrap();
    }
    session.intervene(graph, 1, TOTAL, Some(40)).unwrap();
    session.withdraw(graph, 3, GIVEN).unwrap();
    session
}
fn evolution(store: &mut Store<'_>, first: Pin) -> Evolution<Totals> {
    let base = Graph::open(store, first).unwrap();
    let mut evolution = Evolution::new(Totals, &base, LIMITS).unwrap();
    for tick in 0..TICKS {
        evolution.observe(store, [(GIVEN, tick + 1)]).unwrap();
    }
    evolution.intervene(store, 1, TOTAL, Some(40)).unwrap();
    evolution.withdraw(store, 3, GIVEN).unwrap();
    evolution
}
/// Commit, value, cause and provenance everywhere.
fn results(name: &str, store: &Store<'_>, session: &Session<Totals>) -> String {
    let hex = |pin: Pin| -> String { pin.iter().map(|b| format!("{b:02x}")).collect() };
    let mut out = String::new();
    for tick in 0..session.ticks() {
        let commit = session.revision_at(tick).unwrap();
        for node in Graph::open(store, commit).unwrap().nodes().unwrap() {
            let value = session.value(tick, node.id).unwrap();
            let cause = hex(session.cause(tick, node.id).unwrap());
            let provenance = hex(session.provenance(tick, node.id).unwrap());
            let (id, commit) = (node.id, hex(commit));
            writeln!(
                out,
                "{name} {tick} {id} {value} {commit} {cause} {provenance}"
            )
            .unwrap();
        }
    }
    out
}
#[test]
#[ignore = "writes what this version saves into the directory named by KNOTRAIL_WRITE_SAVED"]
fn write() {
    let dir = env::var_os(OUT).unwrap();
    let dir = Path::new(&dir);
    let mut store = Store::new();
    let first = graph(&mut store);
    let session = session(&Graph::open(&store, first).unwrap());
    let evolution = evolution(&mut store, first);
    let archive = Archive::open(&dir.join(DATABASE), Bytes, 1 << 20).unwrap();
    archive.save(NAMES[0], &session).unwrap();
    archive.save_evolution(NAMES[1], &evolution).unwrap();
    let text =
        results(NAMES[0], &store, &session) + &results(NAMES[1], &store, evolution.session());
    fs::write(dir.join(RESULTS), text).unwrap();
}
#[test]
fn what_0_7_7_saved_continues_without_running_anything_again() {
    let dir = env::temp_dir().join(format!("knotrail-saved-{}", process::id()));
    fs::create_dir(&dir).unwrap();
    fs::write(dir.join(DATABASE), include_bytes!("data/saved-0.7.7.db")).unwrap();
    let expected = include_str!("data/saved-0.7.7.txt");

    let mut store = Store::new();
    let first = graph(&mut store);
    let archive = Arc::new(Archive::open(&dir.join(DATABASE), Bytes, 1 << 20).unwrap());
    let mut resumed = archive
        .resume(NAMES[0], Totals, &store, LIMITS)
        .unwrap()
        .unwrap();
    let graph = Graph::open(&store, first).unwrap();
    let trace = resumed.settle(&graph).unwrap();
    assert_eq!((trace.ran(), trace.reused() > 0), (0, true));
    let mut found = results(NAMES[0], &store, &resumed);
    // It goes on as the session that was never saved does.
    let mut unsaved = session(&graph);
    for session in [&mut resumed, &mut unsaved] {
        session.observe(&graph, [(GIVEN, 70)]).unwrap();
        session.reinstate(&graph, 3, GIVEN).unwrap();
    }
    let ends = [&resumed, &unsaved].map(|session| results(NAMES[0], &store, session));
    assert_eq!(ends[0], ends[1]);

    let resumed = archive.resume_evolution(NAMES[1], Totals, &mut store, LIMITS);
    let (mut resumed, _) = resumed.unwrap().unwrap();
    resumed.settle(&store).unwrap();
    assert_eq!(resumed.session().spent().physical.operations, 0);
    found += &results(NAMES[1], &store, resumed.session());
    assert_eq!(found, expected);
    let mut unsaved = evolution(&mut store, first);
    for evolution in [&mut resumed, &mut unsaved] {
        evolution.observe(&mut store, [(GIVEN, 70)]).unwrap();
        evolution.reinstate(&mut store, 3, GIVEN).unwrap();
    }
    let ends = [&resumed, &unsaved].map(|e| results(NAMES[1], &store, e.session()));
    assert_eq!(ends[0], ends[1]);
    fs::remove_dir_all(&dir).unwrap();
}
