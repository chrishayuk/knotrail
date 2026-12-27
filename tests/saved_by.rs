#![cfg(all(feature = "compute", feature = "sqlite"))]
//! What an earlier release saved continues with all of its evidence. Its results
//! are not found, because causes are built by other rules since v0.9. They are
//! computed again, to the same values, statuses and learned commits.
//!
//! To add a release, copy this file and its files in `tests/data` into a
//! checkout of its tag and change it until it compiles there. Then run the
//! ignored test, with KNOTRAIL_WRITE_SAVED naming a directory. Up to v0.7.7,
//! `Options` is `Limits` with its first three fields only, `waits` returns the
//! list itself, and `Repository::open` takes other arguments. Older ones lack
//! more: leave out the tests that read files, and use `oldest_graph` for v0.4.2.
//!
//! A result is found by its cause. So the example has a use of every kind that a
//! cause can hold.
use knotrail::{
    compute::{
        Archive, Call, Codec, Dependence, Evolution, Evolve, Input, Operations, Options, Read,
        Session, Topic, Wait,
    },
    ordered2::{
        commit, verify_history, Body, Durability, EdgeDecl, Edit, Graph, Occurrence, Outgoing,
        Repository, Store, Verify,
    },
    pin, Id, Pin,
};
use std::{
    cell::Cell,
    env,
    fmt::Write,
    fs,
    path::{Path, PathBuf},
    process,
    sync::Arc,
};

const LIMITS: Options = Options {
    operations: 1 << 20,
    workers: 1,
    remembered: 1 << 20,
    ..Options::DEFAULT
};
const GIVEN: Id = 1;
const TOTAL: Id = 2;
const LEARN: Id = 3;
/// Reads the value of the total and not its history.
const PARITY: Id = 4;
/// Reads those of its candidates that the total points at.
const CHOICE: Id = 5;
/// Waits while the total can be divided by three.
const WAITS: Id = 6;
/// Goes on without it.
const PATIENT: Id = 7;
/// Counts what was learned, without a use of it.
const COUNT: Id = 8;
const TICKS: u64 = 6;
const NAMES: [&str; 2] = ["session", "evolution"];
const OUT: &str = "KNOTRAIL_WRITE_SAVED";
const DATABASE: &str = "saved-0.7.7.db";
const RESULTS: &str = "saved-0.7.7.txt";

thread_local! {
    /// Operations that ran, counted by themselves. One worker runs them all on
    /// the thread of the test.
    static RUNS: Cell<u64> = const { Cell::new(0) };
}
/// Adds what it reads, and its own total of one tick ago. The third occurrence
/// adds a reader of the total whenever the total can be divided by five.
struct Totals;
fn copies() -> Topic {
    Topic::new("copies", &[])
}
impl Operations for Totals {
    type Value = u64;
    type Error = String;
    fn version(&self) -> Pin {
        [9; 32]
    }
    fn method(&self, node: &Occurrence<'_>) -> Option<Pin> {
        (node.id == PARITY).then_some([7; 32])
    }
    fn delay(&self, edge: &Outgoing<'_>) -> u64 {
        u64::from(edge.record.label == "Before")
    }
    fn dependence(&self, edge: &Outgoing<'_>, _: &Occurrence<'_>) -> Dependence {
        match edge.record.label {
            "Value" | "LateValue" => Dependence::Value,
            _ => Dependence::History,
        }
    }
    fn is_candidate(&self, edge: &Outgoing<'_>) -> bool {
        edge.record.label == "Maybe"
    }
    fn select(&self, call: &Call<'_, u64>) -> Result<Vec<Id>, String> {
        let total = call.inputs[0].value().ok_or("no total")?;
        let maybe = call.inputs[1..].iter().map(|input| input.edge.id);
        Ok(maybe.filter(|id| (id + total) % 2 == 0).collect())
    }
    fn waits(&self, call: &Call<'_, u64>) -> Result<Vec<Wait>, String> {
        let read = call.inputs.first().and_then(|input| input.value());
        let is_early = call.node.id == WAITS && read.is_some_and(|total| total % 3 == 0);
        Ok(is_early.then_some(Wait::Declaration).into_iter().collect())
    }
    fn accepts_pending(&self, edge: &Outgoing<'_>) -> bool {
        edge.record.label.starts_with("Late")
    }
    fn topics(&self, node: &Occurrence<'_>, _: &[Outgoing<'_>]) -> Vec<Topic> {
        let is_copy = node.record.label == "Copy";
        is_copy.then(copies).into_iter().collect()
    }
    fn watches(&self, node: &Occurrence<'_>) -> Vec<Topic> {
        (node.id == COUNT).then(copies).into_iter().collect()
    }
    fn identity(&self, value: &u64) -> Pin {
        pin(&value.to_le_bytes())
    }
    fn run(&self, call: Call<'_, u64>) -> Result<u64, String> {
        RUNS.set(RUNS.get() + 1);
        let read: u64 = call.inputs.iter().filter_map(|input| input.value()).sum();
        let late = |input: &&Input<'_, u64>| matches!(input.read(), Read::Pending);
        let late = call.inputs.iter().filter(late).count() as u64;
        let found = call
            .found(&copies())
            .map_or(0, |copies| copies.len() as u64);
        Ok(match call.node.id {
            PARITY => read % 2,
            _ => read + 1000 * late + found + call.observed.copied().unwrap_or(0),
        })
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
    fn version(&self) -> Pin {
        pin(b"u64, little endian")
    }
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
        Edit::PutNode(PARITY, body("Parity")),
        Edit::PutNode(CHOICE, body("Choice")),
        Edit::PutNode(WAITS, body("Waits")),
        Edit::PutNode(PATIENT, body("Patient")),
        Edit::PutNode(COUNT, body("Count")),
        Edit::SetRow(
            TOTAL,
            vec![read(1, GIVEN, "Reads"), read(2, TOTAL, "Before")],
        ),
        Edit::SetRow(LEARN, vec![read(3, TOTAL, "Reads")]),
        Edit::SetRow(PARITY, vec![read(4, TOTAL, "Value")]),
        Edit::SetRow(
            CHOICE,
            vec![
                read(5, TOTAL, "Reads"),
                read(6, GIVEN, "Maybe"),
                read(7, PARITY, "Maybe"),
            ],
        ),
        Edit::SetRow(WAITS, vec![read(8, TOTAL, "Reads")]),
        Edit::SetRow(
            PATIENT,
            vec![read(9, WAITS, "Late"), read(10, WAITS, "LateValue")],
        ),
    ];
    commit(store, &[], &edits).unwrap().admit(store).unwrap()
}
/// What existed in v0.4.2, which has the first of today's layouts.
fn oldest_graph(store: &mut Store<'_>) -> Pin {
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
            // What waits has no value.
            let value = session.value(tick, node.id);
            let value = value.map_or("-".into(), u64::to_string);
            let pin = |pin: Option<Pin>| pin.map_or("-".into(), hex);
            let cause = pin(session.cause(tick, node.id));
            let provenance = pin(session.provenance(tick, node.id));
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
fn scratch(name: &str) -> PathBuf {
    let dir = env::temp_dir().join(format!("knotrail-{name}-{}", process::id()));
    fs::create_dir(&dir).unwrap();
    dir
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
fn what_0_7_7_saved_continues_and_computes_its_results_again() {
    let expected = include_str!("data/saved-0.7.7.txt");
    let saved = include_bytes!("data/saved-0.7.7.db");
    continues("saved-0.7.7", saved, expected, graph);
}
#[test]
fn so_does_what_0_4_2_saved() {
    let expected = include_str!("data/saved-0.4.2.txt");
    let saved = include_bytes!("data/saved-0.4.2.db");
    continues("saved-0.4.2", saved, expected, oldest_graph);
}
/// Where, value and commit are those of the earlier release. No cause and no
/// provenance is.
fn is_the_same_under_other_causes(found: &str, expected: &str) {
    const NONE: &str = "-";
    assert_eq!(found.lines().count(), expected.lines().count());
    for (found, expected) in found.lines().zip(expected.lines()) {
        let [found, expected] = [found, expected].map(|line| line.split(' ').collect::<Vec<_>>());
        assert_eq!(found[..5], expected[..5]);
        for (new, old) in found[5..].iter().zip(&expected[5..]) {
            assert_eq!(*new == NONE, *old == NONE);
            assert!(*new == NONE || new != old);
        }
    }
}
fn continues(name: &str, saved: &[u8], expected: &str, graph: fn(&mut Store<'_>) -> Pin) {
    let dir = scratch(name);
    RUNS.set(0);
    fs::write(dir.join(DATABASE), saved).unwrap();

    let mut store = Store::new();
    let first = graph(&mut store);
    let archive = Arc::new(Archive::open(&dir.join(DATABASE), Bytes, 1 << 20).unwrap());
    let mut resumed = archive
        .resume(NAMES[0], Totals, &store, LIMITS)
        .unwrap()
        .unwrap();
    let graph = Graph::open(&store, first).unwrap();
    let trace = resumed.settle(&graph).unwrap();
    assert!(trace.ran() > 0);
    assert_eq!(RUNS.get(), trace.ran() as u64);
    let mut found = results(NAMES[0], &store, &resumed);
    // Saved again, everything is found.
    archive.save(NAMES[0], &resumed).unwrap();
    RUNS.set(0);
    let again = archive.resume(NAMES[0], Totals, &store, LIMITS);
    let mut again = again.unwrap().unwrap();
    assert_eq!(again.settle(&graph).unwrap().ran(), 0);
    assert_eq!(RUNS.get(), 0);
    assert_eq!(results(NAMES[0], &store, &again), found);
    // It goes on as the session that was never saved does.
    let mut unsaved = session(&graph);
    for session in [&mut resumed, &mut unsaved] {
        session.observe(&graph, [(GIVEN, 70)]).unwrap();
        session.reinstate(&graph, 3, GIVEN).unwrap();
    }
    let ends = [&resumed, &unsaved].map(|session| results(NAMES[0], &store, session));
    assert_eq!(ends[0], ends[1]);

    RUNS.set(0);
    let resumed = archive.resume_evolution(NAMES[1], Totals, &mut store, LIMITS);
    let (mut resumed, _) = resumed.unwrap().unwrap();
    resumed.settle(&store).unwrap();
    assert!(RUNS.get() > 0);
    found += &results(NAMES[1], &store, resumed.session());
    is_the_same_under_other_causes(&found, expected);
    // The old results were not there to be found, which is not damage.
    assert_eq!(archive.rejected(), 0);
    archive.save_evolution(NAMES[1], &resumed).unwrap();
    RUNS.set(0);
    let again = archive.resume_evolution(NAMES[1], Totals, &mut store, LIMITS);
    again.unwrap().unwrap().0.settle(&store).unwrap();
    assert_eq!(RUNS.get(), 0);
    let mut unsaved = evolution(&mut store, first);
    for evolution in [&mut resumed, &mut unsaved] {
        evolution.observe(&mut store, [(GIVEN, 70)]).unwrap();
        evolution.reinstate(&mut store, 3, GIVEN).unwrap();
    }
    let ends = [&resumed, &unsaved].map(|e| results(NAMES[1], &store, e.session()));
    assert_eq!(ends[0], ends[1]);
    fs::remove_dir_all(&dir).unwrap();
}
/// Three commits on two branches. The first two are in a pack.
#[test]
fn what_0_4_2_published_is_read_and_continued() {
    const MAIN: &str = "main";
    const FILE: &str = "graph";
    const PACK: &str = "03041ff5326826f382bf52cd8ffebccc77b08926e7dfe85bd3463e51547976a0";
    let dir = scratch("published");
    let file = dir.join(FILE);
    fs::write(&file, include_bytes!("data/published-0.4.2.db")).unwrap();
    let pack = dir.join(format!("{FILE}.{PACK}.pack"));
    fs::write(pack, include_bytes!("data/published-0.4.2.pack")).unwrap();

    let mut repository = Repository::open(&file, Durability::System).unwrap();
    assert_eq!(repository.unreferenced().unwrap().len(), 0);
    let mut store = repository.load(Verify::Now).unwrap();
    let size = |store: &Store<'_>, branch| {
        let tip = repository.head(branch).unwrap().unwrap();
        verify_history(store, tip, 3).unwrap();
        (tip, Graph::open(store, tip).unwrap().counts().unwrap())
    };
    assert_eq!(size(&store, "early").1, (2, 1));
    let (tip, counts) = size(&store, MAIN);
    assert_eq!(counts, (3, 2));

    let next = commit(&store, &[tip], &[Edit::PutNode(4, body("Step"))]).unwrap();
    repository.publish(MAIN, &next, &[]).unwrap();
    let next = next.admit(&mut store).unwrap();
    repository.compact(&store, 1 << 20).unwrap();
    let store = repository.load(Verify::Now).unwrap();
    verify_history(&store, next, 4).unwrap();
    assert_eq!(repository.head(MAIN).unwrap(), Some(next));
    fs::remove_dir_all(&dir).unwrap();
}
