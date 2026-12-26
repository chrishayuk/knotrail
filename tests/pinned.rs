#![cfg(feature = "ordered2")]
//! Pins the bytes of a small history, so that they cannot change unnoticed
//! and other readers have something to agree with.
use knotrail::{ordered2::*, snapshot::*};
use std::{env, fs, path::Path};

const SEGMENT: &str = "tests/data/ordered2-history.seg";
/// The pin of the segment, then every commit, the last one last.
const SUMMARY: &str = "tests/data/ordered2-history.txt";
/// The graph of the second commit, spelled out for readers in other languages.
const LISTING: &str = "tests/data/ordered2-typed.txt";
/// Set to write the segment again after an intended change of the bytes.
const REWRITE: &str = "KNOTRAIL_REWRITE_PINNED";
const FORGED: &str = "KNOTRAIL_FORGED";
/// Commits, with the import that the others follow.
const COMMITS: usize = 8;
/// Enough for maps of three levels.
const GROWN: Id = 1100;

fn hex(pin: Pin) -> String {
    pin.iter().map(|b| format!("{b:02x}")).collect()
}
/// Numbers that look scattered but are always the same.
fn scatter(n: u64) -> u64 {
    n.wrapping_mul(0x9e37_79b9_7f4a_7c15) >> 17
}
fn edge(id: Id, target: Id, weight: f64, properties: &[(&str, Value<'_>)]) -> EdgeDecl {
    EdgeDecl {
        id,
        target,
        port: (id % 3) as u32,
        weight,
        body: Body::new("USES", id, properties).unwrap(),
    }
}
/// A snapshot with a repeated use, to import.
fn source() -> Vec<u8> {
    let node = |id| Node {
        id,
        label: "Given",
        value: -(id as i64),
        origin: id,
    };
    let to = |target| Edge {
        target,
        port: 0,
        role: "USES",
        weight: 0.5,
        origin: 9,
    };
    let rows = [
        (node(1), &[][..]),
        (node(2), &[to(1), to(1)][..]),
        (node(5), &[to(2), to(1)][..]),
    ];
    encode(&rows, Pin::default(), 1 << 20).unwrap()
}
fn declare(id: Id, label: &str, properties: &[(&str, Value<'_>)]) -> Edit {
    Edit::PutNode(id, Body::new(label, id, properties).unwrap())
}
/// Every type of property, and numbers at the ends of their ranges.
fn every_type() -> [Edit; 3] {
    let resource = Value::Resource([7; 32], u64::MAX);
    let all = [
        ("yes", Value::Bool(true)),
        ("no", Value::Bool(false)),
        ("least", Value::Int(i64::MIN)),
        ("most", Value::Uint(u64::MAX)),
        ("zero", Value::Float(-0.0)),
        ("text", Value::Text("naïve")),
        ("bytes", Value::Bytes(&[0, 255])),
        ("_file", resource),
    ];
    [
        declare(3, "Everything", &all),
        declare(u64::MAX, "Last", &[]),
        Edit::InsertEdge(3, 0, edge(u64::MAX, u64::MAX, -0.0, &all[..2])),
    ]
}
/// Many occurrences, each with up to four uses.
fn growth() -> Vec<Edit> {
    let ids = 100..100 + GROWN;
    let mut edits: Vec<_> = ids
        .clone()
        .map(|id| declare(id, "Op", &[("n", Value::Uint(scatter(id)))]))
        .collect();
    for id in ids {
        let to = |slot| {
            let target = 100 + scatter(id * 4 + slot) % GROWN;
            edge(1000 + id * 4 + slot, target, slot as f64 / 8.0, &[])
        };
        edits.push(Edit::SetRow(id, (0..id % 5).map(to).collect()));
    }
    edits
}
/// One of two branches.
fn left() -> Vec<Edit> {
    vec![
        Edit::RemoveEdge(1),
        Edit::InsertEdge(2, 0, edge(50, 5, 2.0, &[])),
        Edit::InsertEdge(2, 1, edge(51, 5, 2.0, &[])),
        Edit::ReplaceEdge(edge(3, 3, 1.25, &[("why", Value::Text("moved"))])),
    ]
}
fn right() -> Vec<Edit> {
    vec![
        // Still a target until the next edit.
        Edit::RemoveNode(u64::MAX),
        Edit::RemoveEdge(u64::MAX),
        declare(1, "Given", &[]),
        Edit::SetRow(100 + GROWN - 1, vec![]),
    ]
}
/// Moves a use down its row. In between its ID is there twice, and the removal
/// means the first one. The last edit gives no uses to an owner that is not there.
fn moves() -> Vec<Edit> {
    vec![
        Edit::InsertEdge(2, 2, edge(50, 1, 4.0, &[])),
        Edit::RemoveEdge(50),
        Edit::SetRow(77, vec![]),
    ]
}
struct History {
    store: Store<'static>,
    /// Parents before children.
    commits: Vec<Pin>,
}
impl History {
    fn admit(&mut self, commit: Commit) -> Pin {
        let pin = commit.admit(&mut self.store).unwrap();
        self.commits.push(pin);
        pin
    }
    fn add(&mut self, parent: Pin, edits: &[Edit]) -> Pin {
        let next = commit(&self.store, &[parent], edits).unwrap();
        self.admit(next)
    }
    fn new() -> Self {
        let bytes = source();
        let snapshot = Snapshot::open(&bytes, pin(&bytes), 1 << 20).unwrap();
        let mut history = Self {
            store: Store::new(),
            commits: vec![],
        };
        let first = import(&history.store, snapshot).unwrap();
        let first = history.admit(first);
        let typed = history.add(first, &every_type());
        let grown = history.add(typed, &growth());
        let (left, right) = (history.add(grown, &left()), history.add(grown, &right()));
        let merged = merge(&history.store, left, right, COMMITS).unwrap();
        let Merged::Clean(merged) = merged else {
            panic!("the branches change different rows");
        };
        let merged = history.admit(merged);
        let same = history.add(merged, &[]);
        history.add(same, &moves());
        history
    }
    fn graph(&self, commit: Pin) -> Graph<'_> {
        Graph::open(&self.store, commit).unwrap()
    }
    fn summary(&self) -> String {
        let line = |commit: &Pin| {
            let graph = self.graph(*commit);
            let ((nodes, uses), parents) = (graph.counts().unwrap(), graph.parents().unwrap());
            format!(
                "commit {} parents={} occurrences={nodes} uses={uses}\n",
                hex(*commit),
                parents.len()
            )
        };
        self.commits.iter().map(line).collect()
    }
}
/// Text as UTF-8 bytes and floats as bits, so that nothing is rounded.
fn value(value: Value<'_>) -> String {
    let bytes = |bytes: &[u8]| bytes.iter().map(|b| format!("{b:02x}")).collect::<String>();
    match value {
        Value::Bool(v) => format!("bool {v}"),
        Value::Int(v) => format!("int {v}"),
        Value::Uint(v) => format!("uint {v}"),
        Value::Float(v) => format!("float {:016x}", v.to_bits()),
        Value::Text(v) => format!("text {}", bytes(v.as_bytes())),
        Value::Bytes(v) => format!("bytes {}", bytes(v)),
        Value::Resource(pin, len) => format!("resource {} {len}", hex(pin)),
    }
}
fn list(graph: &Graph<'_>) -> String {
    let record = |r: Record<'_>| {
        let line = |(name, v): (&str, _)| format!("  {name} {}\n", value(v));
        let properties: String = r.properties().map(line).collect();
        format!("{} {}\n{properties}", r.origin, r.label)
    };
    let mut out = String::new();
    for node in graph.nodes().unwrap() {
        out += &format!("node {} {}", node.id, record(node.record));
        for u in graph.row(node.id).unwrap().uses() {
            let weight = u.weight.to_bits();
            out += &format!(
                "use {} {} {} {} {weight:016x} {}",
                u.slot,
                u.id,
                u.target,
                u.port,
                record(u.record)
            );
        }
    }
    out
}
#[test]
fn the_bytes_of_a_history_stay_the_same() {
    let history = History::new();
    let tip = *history.commits.last().unwrap();
    assert_eq!(verify_history(&history.store, tip, COMMITS), Ok(COMMITS));
    let segment = compact(&history.store, &[tip], COMMITS).unwrap();
    let summary = format!("segment {}\n{}", hex(segment.pin()), history.summary());
    let listing = list(&history.graph(history.commits[1]));
    for (name, bytes) in [
        (SEGMENT, segment.bytes()),
        (SUMMARY, summary.as_bytes()),
        (LISTING, listing.as_bytes()),
    ] {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(name);
        if env::var_os(REWRITE).is_some() {
            fs::write(&path, bytes).unwrap();
        }
        assert!(fs::read(&path).unwrap() == bytes, "{name} differs");
    }
}
/// Asks about the histories that scripts/check-ordered2.py forged when it ran
/// with the same variable. Every digest in them is right.
#[test]
#[ignore = "needs forged histories"]
fn both_readers_judge_forged_histories_alike() {
    let directory = env::var_os(FORGED).expect("a directory of forged histories");
    let mut differ = vec![];
    for file in fs::read_dir(directory).unwrap() {
        let path = file.unwrap().path();
        let bytes = fs::read(&path).unwrap();
        let (accepted, bytes) = bytes.split_first().unwrap();
        let (segment, bytes) = bytes.split_first_chunk().unwrap();
        let (tip, bytes) = bytes.split_first_chunk().unwrap();
        let mut store = Store::new();
        let judge = store
            .attach(bytes, *segment, Verify::Now)
            .and_then(|()| verify_history(&store, *tip, 100));
        if judge.is_ok() != (*accepted == 1) {
            differ.push((path, judge));
        }
    }
    assert!(differ.is_empty(), "{differ:#?}");
}
