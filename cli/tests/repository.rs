//! What the tool says about a repository, against what the library
//! says, and that looking changes nothing.
use knotrail::{
    ordered2::{
        analysis::{path, reach, Direction},
        commit, diff, merge, verify_history, Body, Durability, EdgeDecl, Edit, Graph, Merged,
        Outgoing, Record, Repository, Store, Value as Property, Verify,
    },
    Id, Pin,
};
use knotrail_cli::{hex, FORMAT};
use serde_json::{json, Value};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
    sync::atomic::{AtomicBool, Ordering},
    time::SystemTime,
};

#[path = "../../tests/stored/seal.rs"]
mod seal;

const FILE: &str = "graph.commits";
const MAIN: &str = "main";
const SIDE: &str = "side";
const LIMIT: usize = 1 << 10;
const EVERY_USE: u64 = 1 << 10;

struct Home(PathBuf);
impl Drop for Home {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
impl Home {
    fn new(test: &str) -> Self {
        let name = format!("knotrail-repository-{test}-{}", std::process::id());
        let home = std::env::temp_dir().join(name);
        fs::create_dir(&home).unwrap();
        Self(home)
    }
    fn file(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
    fn run(&self, args: &[&str]) -> Output {
        let mut command = Command::new(env!("CARGO_BIN_EXE_knotrail"));
        command.current_dir(&self.0).args(args).output().unwrap()
    }
    /// What it says, without the version that every output has.
    fn ok(&self, args: &[&str]) -> Value {
        let out = self.run(args);
        let reason = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "{args:?}: {reason}");
        let mut said: Value = serde_json::from_slice(&out.stdout).unwrap();
        let format = said.as_object_mut().unwrap().remove("format");
        assert_eq!(format, Some(json!(FORMAT)));
        said
    }
    fn refuses(&self, args: &[&str], reason: &str) {
        let out = self.run(args);
        let said = String::from_utf8_lossy(&out.stderr);
        assert_eq!(out.status.code(), Some(1), "{args:?}");
        assert!(
            out.stdout.is_empty() && said.contains(reason),
            "{args:?}: {said}"
        );
    }
    /// Every name in the directory with its bytes and the time of its change.
    fn everything(&self) -> BTreeMap<PathBuf, (Vec<u8>, SystemTime)> {
        let (mut found, mut open) = (BTreeMap::new(), vec![self.0.clone()]);
        while let Some(directory) = open.pop() {
            for entry in fs::read_dir(directory).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    open.push(path);
                    continue;
                }
                let changed = fs::metadata(&path).unwrap().modified().unwrap();
                found.insert(path.clone(), (fs::read(&path).unwrap(), changed));
            }
        }
        found
    }
}
fn body(label: &str, properties: &[(&str, Property<'_>)]) -> Body {
    Body::new(label, 7, properties).unwrap()
}
fn put(id: Id, label: &str) -> Edit {
    Edit::PutNode(id, body(label, &[]))
}
fn edge(id: Id, target: Id, weight: f64) -> EdgeDecl {
    EdgeDecl {
        id,
        target,
        port: id as u32 % 3,
        weight,
        body: body("READS", &[("why", Property::Text("because \"it\" is so"))]),
    }
}
/// The commits by the names that the tests give them.
struct Made {
    repository: Repository,
    store: Store<'static>,
    first: Pin,
    second: Pin,
    side: Pin,
    merged: Pin,
    last: Pin,
}
/// Two branches that part and are merged. All but the last commit are in a pack.
fn made(file: &Path) -> Made {
    let mut repository = Repository::create(file, Durability::System).unwrap();
    let mut store = Store::new();
    let every = body(
        "Every",
        &[
            ("a_bool", Property::Bool(true)),
            ("an_int", Property::Int(i64::MIN)),
            ("a_uint", Property::Uint(u64::MAX)),
            ("a_zero", Property::Float(-0.0)),
            ("a_float", Property::Float(0.1 + 0.2)),
            ("a_text", Property::Text("naïve \n line")),
            ("some_bytes", Property::Bytes(&[0, 255, 16])),
            ("a_resource", Property::Resource([0xab; 32], u64::MAX)),
        ],
    );
    let nodes = [
        Edit::PutNode(1, every),
        put(2, "Sum"),
        put(3, "Sum"),
        put(9, "Alone"),
    ];
    let rows = [
        Edit::SetRow(2, vec![edge(20, 1, -0.0), edge(21, 1, 0.1)]),
        Edit::SetRow(3, vec![edge(30, 2, 1.0), edge(31, 1, 1e-300)]),
    ];
    let first = next(
        &mut repository,
        &mut store,
        MAIN,
        &[],
        &[nodes.to_vec(), rows.to_vec()].concat(),
    );
    repository.branch(SIDE, MAIN).unwrap();
    let edits = [put(4, "Late"), Edit::RemoveEdge(20)];
    let second = next(&mut repository, &mut store, MAIN, &[first], &edits);
    let edits = [
        Edit::RemoveNode(9),
        Edit::InsertEdge(3, 0, edge(32, 2, 2.0)),
    ];
    let side = next(&mut repository, &mut store, SIDE, &[first], &edits);
    let Merged::Clean(both) = merge(&store, second, side, LIMIT).unwrap() else {
        panic!("a conflict");
    };
    repository.publish(MAIN, &both, &[]).unwrap();
    let merged = both.admit(&mut store).unwrap();
    repository.compact(&store, &[], LIMIT).unwrap();
    let mut store = repository.load(Verify::Now).unwrap();
    let edits = [Edit::ReplaceEdge(edge(21, 1, 0.5)), put(5, "Last")];
    let last = next(&mut repository, &mut store, MAIN, &[merged], &edits);
    Made {
        repository,
        store,
        first,
        second,
        side,
        merged,
        last,
    }
}
fn next(
    repository: &mut Repository,
    store: &mut Store<'static>,
    branch: &str,
    parents: &[Pin],
    edits: &[Edit],
) -> Pin {
    let next = commit(store, parents, edits).unwrap();
    repository.publish(branch, &next, &[]).unwrap();
    next.admit(store).unwrap()
}
fn text(value: &Value) -> &str {
    value.as_str().unwrap()
}
fn number<T: std::str::FromStr>(value: &Value) -> T {
    text(value).parse().ok().unwrap()
}
fn unhex(text: &str) -> Vec<u8> {
    let digits = (0..text.len()).step_by(2);
    digits
        .map(|i| u8::from_str_radix(&text[i..i + 2], 16).unwrap())
        .collect()
}
/// Turn what the tool printed back into a declaration. If the bytes are the
/// same, nothing was lost.
fn declared(said: &Value) -> Body {
    enum Kept {
        Text(String),
        Bytes(Vec<u8>),
        Plain(Property<'static>),
    }
    let one = |property: &Value| {
        let value = &property["value"];
        let kept = match text(&property["type"]) {
            "bool" => Kept::Plain(Property::Bool(value.as_bool().unwrap())),
            "int" => Kept::Plain(Property::Int(number(value))),
            "uint" => Kept::Plain(Property::Uint(number(value))),
            "float" => Kept::Plain(Property::Float(number(value))),
            "text" => Kept::Text(text(value).into()),
            "bytes" => Kept::Bytes(unhex(text(value))),
            "resource" => {
                let pin = unhex(text(&value["pin"])).try_into().unwrap();
                Kept::Plain(Property::Resource(pin, number(&value["length"])))
            }
            other => panic!("{other}"),
        };
        (text(&property["name"]).to_string(), kept)
    };
    let kept: Vec<_> = said["properties"]
        .as_array()
        .unwrap()
        .iter()
        .map(one)
        .collect();
    let borrowed = kept.iter().map(|(name, kept)| {
        let value = match kept {
            Kept::Text(text) => Property::Text(text),
            Kept::Bytes(bytes) => Property::Bytes(bytes),
            Kept::Plain(value) => *value,
        };
        (name.as_str(), value)
    });
    let borrowed: Vec<_> = borrowed.collect();
    Body::new(text(&said["label"]), number(&said["origin"]), &borrowed).unwrap()
}
fn is_declared(said: &Value, record: Record<'_>) -> bool {
    declared(said) == Body::from(record)
}
fn is_use(said: &Value, edge: &Outgoing<'_>) -> bool {
    let ids = [&said["owner"], &said["id"], &said["target"]].map(number::<Id>);
    ids == [edge.owner, edge.id, edge.target]
        && said["slot"] == edge.slot
        && said["port"] == edge.port
        && number::<f64>(&said["weight"]).to_bits() == edge.weight.to_bits()
        && is_declared(said, edge.record)
}
fn are_uses(said: &Value, uses: &[Outgoing<'_>]) -> bool {
    let said = said.as_array().unwrap();
    said.len() == uses.len() && said.iter().zip(uses).all(|(said, edge)| is_use(said, edge))
}
fn ids(said: &Value) -> Vec<Id> {
    let said = said.as_array().unwrap().iter();
    said.map(|one| number(&one["id"])).collect()
}

#[test]
fn branches_and_commits_are_those_of_the_library() {
    let home = Home::new("log");
    let made = made(&home.file(FILE));
    let said = home.ok(&["inspect", FILE]);
    assert_eq!(
        (&said["profile"], &said["packs"]),
        (&json!("ordered2"), &json!(1))
    );
    let summary = |pin: &Pin| {
        let graph = Graph::open(&made.store, *pin).unwrap();
        let (nodes, edges) = graph.counts().unwrap();
        let parents: Vec<_> = graph.parents().unwrap().into_iter().map(hex).collect();
        json!({"commit": hex(*pin), "state": hex(graph.state()), "parents": parents, "occurrences": nodes, "uses": edges})
    };
    let (objects, bytes) = made.repository.load(Verify::Now).unwrap().size();
    assert_eq!(
        (&said["objects"], &said["bytes"]),
        (&json!(objects), &json!(bytes))
    );
    let one = |(name, tip): (String, Pin)| {
        let mut one = summary(&tip);
        assert_eq!(home.ok(&["inspect", FILE, &name]), one);
        assert_eq!(home.ok(&["verify", FILE, &hex(tip).to_uppercase()]), one);
        one["name"] = json!(name);
        one
    };
    let branches = made.repository.branches().unwrap();
    assert_eq!(
        branches,
        [(MAIN.into(), made.last), (SIDE.into(), made.side)]
    );
    let branches: Vec<Value> = branches.into_iter().map(one).collect();
    assert_eq!(said["branches"], json!(branches));

    let said = home.ok(&["log", FILE, MAIN]);
    let order = [made.last, made.merged, made.second, made.side, made.first];
    let log: Vec<Value> = order.iter().map(summary).collect();
    assert_eq!(
        said,
        json!({"commit": hex(made.last), "revisions": 5, "log": log})
    );
    let two = home.ok(&["log", FILE, MAIN, "2"]);
    assert_eq!(
        (&two["revisions"], &two["log"]),
        (&json!(5), &json!(log[..2]))
    );
    let side = home.ok(&["log", FILE, SIDE]);
    assert_eq!(side["log"], json!([log[3], log[4]]));
}
#[test]
fn an_occurrence_is_shown_whole() {
    let home = Home::new("show");
    let made = made(&home.file(FILE));
    for commit in [made.first, made.second, made.side, made.merged, made.last] {
        let graph = Graph::open(&made.store, commit).unwrap();
        for node in graph.nodes().unwrap() {
            let id = node.id.to_string();
            let said = home.ok(&["show", FILE, &hex(commit), &id]);
            assert_eq!(
                (&said["commit"], &said["id"]),
                (&json!(hex(commit)), &json!(id))
            );
            assert!(is_declared(&said, node.record), "{said}");
            assert!(
                are_uses(&said["reads"], graph.row(node.id).unwrap().uses()),
                "{said}"
            );
            let readers = graph.incoming(node.id).unwrap().into_iter();
            let readers: Vec<_> = readers.map(|r| graph.edge(r.edge).unwrap()).collect();
            assert!(are_uses(&said["read_by"], &readers), "{said}");
        }
    }
    let types = home.ok(&["show", FILE, MAIN, "1"]);
    assert_eq!(types["properties"].as_array().unwrap().len(), 8);
    home.refuses(&["show", FILE, MAIN, "9"], "there is no occurrence 9");
    home.refuses(&["show", FILE, MAIN, "x"], "expected an ID");
}
#[test]
fn a_difference_is_that_of_the_library() {
    let home = Home::new("diff");
    let made = made(&home.file(FILE));
    let all = [made.first, made.second, made.side, made.merged, made.last];
    for (from, to) in all.iter().flat_map(|a| all.iter().map(move |b| (*a, *b))) {
        let [a, b] = [from, to].map(|pin| Graph::open(&made.store, pin).unwrap());
        let expected = diff(&a, &b).unwrap();
        let said = home.ok(&["diff", FILE, &hex(from), &hex(to)]);
        assert_eq!(
            (&said["from"], &said["to"]),
            (&json!(hex(from)), &json!(hex(to)))
        );
        assert_eq!(
            ids(&said["nodes"]),
            expected.nodes.iter().map(|c| c.id).collect::<Vec<_>>()
        );
        assert_eq!(
            ids(&said["edges"]),
            expected.edges.iter().map(|c| c.id).collect::<Vec<_>>()
        );
        for (said, change) in said["nodes"]
            .as_array()
            .unwrap()
            .iter()
            .zip(&expected.nodes)
        {
            for (said, side) in [
                (&said["before"], change.before),
                (&said["after"], change.after),
            ] {
                assert_eq!(said.is_null(), side.is_none());
                assert!(side.is_none_or(|node| is_declared(said, node.record)));
            }
        }
        for (said, change) in said["edges"]
            .as_array()
            .unwrap()
            .iter()
            .zip(&expected.edges)
        {
            for (said, side) in [
                (&said["before"], &change.before),
                (&said["after"], &change.after),
            ] {
                assert_eq!(said.is_null(), side.is_none());
                assert!(side.as_ref().is_none_or(|edge| is_use(said, edge)));
            }
        }
    }
    let branches = home.ok(&["diff", FILE, SIDE, MAIN]);
    assert_eq!(
        (&branches["from"], &branches["to"]),
        (&json!(hex(made.side)), &json!(hex(made.last)))
    );
}
#[test]
fn reach_and_why_are_those_of_the_library() {
    let home = Home::new("reach");
    let made = made(&home.file(FILE));
    let graph = Graph::open(&made.store, made.side).unwrap();
    let nodes = graph.nodes().unwrap();
    for node in &nodes {
        let id = node.id.to_string();
        let said = home.ok(&["reach", FILE, SIDE, &id]);
        assert_eq!(
            (&said["commit"], &said["label"]),
            (&json!(hex(made.side)), &json!(node.record.label))
        );
        for (said, way) in [
            (&said["depends_on"], Direction::Inputs),
            (&said["needed_by"], Direction::Readers),
        ] {
            let expected = reach(&graph, [node.id], way, |_| true, EVERY_USE).unwrap();
            assert_eq!(ids(said), expected[1..]);
        }
        for other in &nodes {
            let said = home.ok(&["why", FILE, SIDE, &id, &other.id.to_string()]);
            let expected = path(&graph, node.id, other.id, |_| true, EVERY_USE).unwrap();
            assert_eq!(said["is_dependent"], expected.is_some());
            let steps = said["path"].as_array().map(|steps| {
                let one = |step: &Value| {
                    (
                        number(&step["id"]),
                        step["slot"].as_u64().unwrap() as usize,
                        number(&step["reads"]["id"]),
                    )
                };
                steps.iter().map(one).collect::<Vec<(Id, usize, Id)>>()
            });
            let expected =
                expected.map(|way| way.iter().map(|e| (e.owner, e.slot, e.target)).collect());
            assert_eq!(steps, expected);
        }
    }
    home.refuses(&["reach", FILE, SIDE, "77"], "there is no occurrence 77");
    home.refuses(&["why", FILE, SIDE, "3", "77"], "there is no occurrence 77");
}
#[test]
fn an_audit_covers_all_that_is_reachable() {
    let home = Home::new("audit");
    let made = made(&home.file(FILE));
    let count = |tip| verify_history(&made.store, tip, LIMIT).unwrap();
    for (at, tip) in [(MAIN, made.last), (SIDE, made.side)] {
        let expected = json!({"commit": hex(tip), "revisions": count(tip)});
        assert_eq!(home.ok(&["audit", FILE, at, "5"]), expected);
        assert_eq!(home.ok(&["audit", FILE, &hex(tip), "5"]), expected);
    }
    assert_eq!(
        home.ok(&["audit", FILE, "5"]),
        json!({"branches": 2, "revisions": 5})
    );
    home.refuses(&["audit", FILE, "4"], "more than 4 commits");
    home.refuses(&["audit", FILE, MAIN, "4"], "more than 4 commits");
}
#[test]
fn a_commit_is_named_by_a_branch_or_by_its_first_digits() {
    let home = Home::new("names");
    let mut made = made(&home.file(FILE));
    let commit = |at: &str| home.ok(&["log", FILE, at])["commit"].clone();
    let full = hex(made.second);
    for at in [&full, &full[..4], &full[..9], &full.to_uppercase()] {
        assert_eq!(commit(at), full);
    }
    for at in [&full[..3], "", "nothing", "ffffffff", &format!("{full}0")] {
        home.refuses(&["log", FILE, at], "there is no branch or commit");
    }
    // Commits until two begin alike. A commit has 16 bits in four digits.
    let mut tips = BTreeMap::from([(full[..4].to_string(), made.second)]);
    let mut tip = made.last;
    let (start, one, other) = loop {
        let id = 1000 + tips.len() as Id;
        tip = next(
            &mut made.repository,
            &mut made.store,
            MAIN,
            &[tip],
            &[put(id, "More")],
        );
        let start = hex(tip)[..4].to_string();
        if let Some(one) = tips.insert(start.clone(), tip) {
            break (start, one, tip);
        }
    };
    home.refuses(&["log", FILE, &start], "more than one commit");
    assert_eq!(commit(&hex(one)), hex(one));
    assert_eq!(commit(&hex(other)), hex(other));
    // A branch whose name is the beginning of another commit is no guess.
    let begins = &hex(made.first)[..6];
    made.repository.branch(begins, SIDE).unwrap();
    home.refuses(&["log", FILE, begins], "more than one commit");
    // Its own tip is the same commit either way.
    made.repository.branch(&hex(made.side), SIDE).unwrap();
    assert_eq!(commit(&hex(made.side)), hex(made.side));
}
#[test]
fn verify_takes_a_whole_commit_only() {
    let home = Home::new("whole");
    let mut made = made(&home.file(FILE));
    let (tip, unknown) = (hex(made.side), "0".repeat(64));
    home.ok(&["verify", FILE, &tip]);
    for part in [MAIN, SIDE, &tip[..8], &tip[..63], &format!("{tip}0"), ""] {
        home.refuses(&["verify", FILE, part], "needs all 64 digits");
    }
    home.refuses(&["verify", FILE, &unknown], "there is no branch or commit");
    // The name of a branch does not stand for a commit either.
    made.repository.branch(&unknown, SIDE).unwrap();
    home.refuses(&["verify", FILE, &unknown], "there is no commit");
}
/// Everything that can be asked without writing.
fn ask_everything(home: &Home, file: &str) {
    let tip = home.ok(&["inspect", file, MAIN]);
    for args in [
        &["inspect", file][..],
        &["inspect", file, SIDE],
        &["verify", file, tip["commit"].as_str().unwrap()],
        &[
            "query",
            file,
            MAIN,
            "99",
            "MATCH (a)<-[:USES*1..3]-(b) RETURN b",
        ],
        &["log", file, MAIN],
        &["show", file, MAIN, "1"],
        &["diff", file, MAIN, SIDE],
        &["reach", file, MAIN, "1"],
        &["why", file, MAIN, "3", "1"],
        &["audit", file, "9"],
        &["audit", file, SIDE, "9"],
    ] {
        home.ok(args);
    }
}
#[test]
fn looking_changes_no_byte_and_creates_no_file() {
    let home = Home::new("untouched");
    let made = made(&home.file(FILE));
    // While another process has it open, with commits in the write-ahead log.
    let before = home.everything();
    assert!(before[&home.file("graph.commits-wal")].0.len() > 1000);
    ask_everything(&home, FILE);
    assert!(home.everything() == before);

    // As a killed process leaves it.
    let killed = Home::new("killed");
    for (path, (bytes, _)) in &before {
        fs::write(
            killed.file(path.file_name().unwrap().to_str().unwrap()),
            bytes,
        )
        .unwrap();
    }
    let left = killed.everything();
    ask_everything(&killed, FILE);
    assert!(killed.everything() == left);
    let last = home.ok(&["log", FILE, MAIN]);
    assert_eq!(last, killed.ok(&["log", FILE, MAIN]));
    // Stopped while closing, or copied without the index of the log.
    fs::remove_file(killed.file("graph.commits-shm")).unwrap();
    let left = killed.everything();
    for advice in [
        "a process was stopped here",
        "Repository::open",
        "copy the file",
    ] {
        killed.refuses(&["inspect", FILE], advice);
    }
    assert!(killed.everything() == left);

    // Closed, in a directory that takes no new files.
    drop(made.repository);
    let before = home.everything();
    assert!(!home.file("graph.commits-wal").exists());
    ask_everything(&home, FILE);
    assert!(home.everything() == before);
    assert_eq!(last, home.ok(&["log", FILE, MAIN]));

    // A name with characters that mean something in a URI.
    let odd = Home::new("odd?a=b#c%20d");
    for (path, (bytes, _)) in &before {
        let name = path.file_name().unwrap().to_str().unwrap();
        fs::write(odd.file(&name.replace(FILE, "100%?mode=rwc#ü")), bytes).unwrap();
    }
    let before = odd.everything();
    ask_everything(&odd, "100%?mode=rwc#ü");
    assert!(odd.everything() == before);
}
#[test]
fn a_missing_file_is_named_and_not_created() {
    let home = Home::new("missing");
    let pin = "0".repeat(64);
    for args in [
        &["inspect", "typo"][..],
        &["log", "typo", MAIN],
        &["show", "typo", MAIN, "1"],
        &["diff", "typo", MAIN, SIDE],
        &["reach", "typo", MAIN, "1"],
        &["why", "typo", MAIN, "3", "1"],
        &["audit", "typo", "9"],
        &["audit", "typo", MAIN, "9"],
        &["verify", "typo", &pin],
        &[
            "query",
            "typo",
            MAIN,
            "9",
            "MATCH (a)-[:USES]->(b) RETURN b",
        ],
        &["view", "typo", MAIN, "new"],
        &["repoint", "typo", MAIN, "1", "0", "2", MAIN],
    ] {
        home.refuses(args, "there is no file typo");
    }
    assert!(home.everything().is_empty());
}
#[test]
fn other_files_are_refused_by_what_they_are() {
    let home = Home::new("foreign");
    let made = made(&home.file(FILE));
    let pack = made.repository.packs().unwrap().remove(0).path;
    let pack = pack.file_name().unwrap().to_str().unwrap();
    let grid = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../workbench/Fixtures/grid.ktr"
    );
    let grid = fs::read(grid).unwrap();
    fs::write(home.file("snapshot"), &grid).unwrap();
    // The table of an ordered1 journal. Only the converter reads one.
    let journal = rusqlite::Connection::open(home.file("journal")).unwrap();
    journal
        .execute_batch("CREATE TABLE qgraph_v1(root BLOB PRIMARY KEY, data BLOB NOT NULL)")
        .unwrap();
    drop(journal);
    home.ok(&["live", "demo", "shop"]);
    let database = rusqlite::Connection::open(home.file("database")).unwrap();
    database
        .execute_batch("PRAGMA journal_mode=WAL; CREATE TABLE t(x)")
        .unwrap();
    drop(database);
    fs::write(home.file("text"), "hello").unwrap();
    fs::write(home.file("empty"), "").unwrap();
    let live = format!("shop{}graph.db", std::path::MAIN_SEPARATOR);
    let before = home.everything();
    for (file, what) in [
        (
            "snapshot",
            "ordered1 snapshot and not a repository. Turn it into one with knotrail-convert",
        ),
        (
            "journal",
            "journal is a SQLite database of something else and not a repository. If it is an \
             ordered1 journal, turn it into a repository with knotrail-convert",
        ),
        ("database", "database is a SQLite database"),
        (pack, "is a pack of a repository"),
        ("text", "text is nothing that knotrail knows"),
        ("empty", "empty is nothing that knotrail knows"),
        ("shop", "shop is a directory"),
    ] {
        for args in [
            &["inspect", file][..],
            &["verify", file, MAIN],
            &["query", file, MAIN, "9", "MATCH (a)-[:FEEDS]->(b) RETURN b"],
            &["view", file, MAIN, "new"],
            &["repoint", file, MAIN, "1", "0", "5", MAIN],
            &["log", file, MAIN],
            &["show", file, MAIN, "1"],
            &["audit", file, "3"],
            &["audit", file, MAIN, "3"],
        ] {
            home.refuses(args, what);
        }
    }
    assert!(home.everything() == before);
    let older = include_bytes!("../../tests/data/published-0.4.2.db");
    fs::write(home.file("older"), older).unwrap();
    let saved = include_bytes!("../../tests/data/saved-0.7.7.db");
    fs::write(home.file("saved"), saved).unwrap();
    home.refuses(&["log", "saved", MAIN], "sessions saved by v0.4 to v0.8");
    for args in [&["log", "older", MAIN][..], &["audit", "older", "3"]] {
        home.refuses(args, "written by v0.4 to v0.8");
        home.refuses(args, "knotrail-convert");
    }
    // A live graph keeps a repository, which can be looked into.
    assert_eq!(home.ok(&["inspect", &live])["profile"], "ordered2");
    // A release before 0.8 could add its tables to a journal. The converter is
    // named for it all the same.
    let older = rusqlite::Connection::open(home.file("journal")).unwrap();
    older.execute_batch("PRAGMA journal_mode=WAL; CREATE TABLE ordered2_head(branch TEXT PRIMARY KEY, tip BLOB NOT NULL) STRICT;").unwrap();
    drop(older);
    home.refuses(&["inspect", "journal"], "knotrail-convert converts it");
}
/// Also with a log that a stopped process left, and while somebody has the file open.
#[test]
fn older_sessions_are_refused_and_no_file_beside_them_changes() {
    let home = Home::new("left");
    let files = [
        (
            "saved",
            &include_bytes!("../../tests/data/left-0.8.0.db")[..],
        ),
        (
            "saved-wal",
            include_bytes!("../../tests/data/left-0.8.0.log"),
        ),
    ];
    for (name, bytes) in files {
        fs::write(home.file(name), bytes).unwrap();
    }
    let tried = || {
        let before = home.everything();
        for args in [
            &["inspect", "saved"][..],
            &["log", "saved", MAIN],
            &["repoint", "saved", MAIN, "1", "0", "5", MAIN],
            &["demo", "saved"],
        ] {
            let what = match args[0] {
                "demo" => "saved is there already",
                _ => "a file of sessions saved by v0.4 to v0.8",
            };
            home.refuses(args, what);
            assert!(home.everything() == before, "{args:?}");
        }
    };
    tried();
    let held = rusqlite::Connection::open(home.file("saved")).unwrap();
    let count = "SELECT count(*) FROM compute_session";
    held.query_row(count, [], |_| Ok(())).unwrap();
    assert!(home.file("saved-shm").exists());
    tried();
}
#[test]
fn damage_is_refused_in_words() {
    let home = Home::new("damaged");
    let made = made(&home.file(FILE));
    let pack = made.repository.packs().unwrap().remove(0).path;
    drop(made.repository);
    let good = fs::read(&pack).unwrap();
    let asked = [
        &["inspect", FILE][..],
        &["log", FILE, MAIN],
        &["audit", FILE, "9"],
    ];
    let name = pack.file_name().unwrap().to_str().unwrap();

    let mut bytes = good.clone();
    let middle = bytes.len() / 2;
    bytes[middle] ^= 1;
    fs::write(&pack, &bytes).unwrap();
    asked
        .iter()
        .for_each(|args| home.refuses(args, &format!("{name} is damaged")));
    fs::write(&pack, &good[..good.len() - 1]).unwrap();
    let cut = format!("a pack has {} bytes and not {}", good.len() - 1, good.len());
    asked.iter().for_each(|args| home.refuses(args, &cut));
    fs::remove_file(&pack).unwrap();
    asked
        .iter()
        .for_each(|args| home.refuses(args, "a pack cannot be read"));
    fs::write(&pack, &good).unwrap();
    asked.iter().for_each(|args| _ = home.ok(args));
    let count = |by: &str| {
        let database = rusqlite::Connection::open(home.file(FILE)).unwrap();
        let sql = format!("UPDATE knotrail_head SET commits=commits{by}");
        database.execute(&sql, []).unwrap();
        seal::seal(&database);
    };
    count("+1");
    home.ok(&["log", FILE, MAIN]);
    for args in [&["audit", FILE, "9"][..], &["audit", FILE, MAIN, "9"]] {
        home.refuses(args, "commits, and the repository says");
    }
    count("-1");
    home.ok(&["audit", FILE, "9"]);

    // A row whose bytes no longer match, and a tip that nobody stored.
    let change = |sql: &str| {
        let database = rusqlite::Connection::open(home.file(FILE)).unwrap();
        assert_eq!(database.execute(sql, []).unwrap(), 1);
        seal::seal(&database);
    };
    change("UPDATE knotrail_head SET tip=zeroblob(32) WHERE branch='side'");
    let nobody = format!("commit {} cannot be read", "0".repeat(64));
    for args in [
        &["inspect", FILE][..],
        &["log", FILE, SIDE],
        &["audit", FILE, "9"],
    ] {
        home.refuses(args, &nobody);
    }
    // The other branch is as good as before.
    home.ok(&["log", FILE, MAIN]);
    change("UPDATE knotrail_part SET data=zeroblob(length(data))");
    asked
        .iter()
        .for_each(|args| home.refuses(args, "graph.commits is damaged"));
    let database = fs::read(home.file(FILE)).unwrap();
    fs::write(home.file(FILE), &database[..5000]).unwrap();
    asked
        .iter()
        .for_each(|args| home.refuses(args, "graph.commits"));
}
/// Every commit can be read, and nothing can be published any more.
#[test]
fn an_audit_names_segments_that_are_out_of_order() {
    let home = Home::new("disorder");
    let mut made = made(&home.file(FILE));
    let mut tip = made.last;
    for id in 1000..1003 {
        let (repository, store) = (&mut made.repository, &mut made.store);
        tip = next(repository, store, MAIN, &[tip], &[put(id, "More")]);
    }
    drop(made);
    let database = rusqlite::Connection::open(home.file(FILE)).unwrap();
    database
        .execute_batch("PRAGMA wal_checkpoint(TRUNCATE)")
        .unwrap();
    let (root, size, rows): (i64, i64, i64) = database
        .query_row(
            "SELECT rootpage,(SELECT page_size FROM pragma_page_size),
                (SELECT count(*) FROM knotrail_segment)
             FROM sqlite_schema WHERE name='knotrail_segment'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .unwrap();
    drop(database);
    assert!(rows > 1);
    home.ok(&["audit", FILE, "9"]);
    // The places of the first two rows, after the 8 bytes at the start of a page.
    let mut bytes = fs::read(home.file(FILE)).unwrap();
    let at = usize::try_from((root - 1) * size).unwrap() + 8;
    bytes[at..at + 4].rotate_left(2);
    fs::write(home.file(FILE), bytes).unwrap();
    home.ok(&["log", FILE, MAIN]);
    for args in [&["audit", FILE, "9"][..], &["audit", FILE, MAIN, "9"]] {
        home.refuses(args, "out of order. Take the last good backup");
    }
    // That says where it comes from, and is as good as any other.
    let (_, recovered) = Repository::recover(&home.file(FILE), &home.file("new")).unwrap();
    assert_eq!(
        (recovered.segments, recovered.parts, recovered.notes),
        (2, 0, 0)
    );
    let said = home.ok(&["audit", "new", "9"]);
    let text = said["recovered"][0].as_str().unwrap();
    assert!(text.starts_with("knotrail.recovered 1\nlineage "), "{text}");
}
#[test]
fn a_writer_beside_it_never_makes_an_answer_wrong() {
    let home = Home::new("busy");
    let Made {
        repository,
        mut store,
        last,
        ..
    } = made(&home.file(FILE));
    drop(repository);
    /// Ends the writer, also when the test fails.
    struct Done<'a>(&'a AtomicBool);
    impl Drop for Done<'_> {
        fn drop(&mut self) {
            self.0.store(true, Ordering::Relaxed);
        }
    }
    let is_done = AtomicBool::new(false);
    std::thread::scope(|scope| {
        let writer = scope.spawn(|| {
            let (mut tip, mut id) = (last, 100);
            while !is_done.load(Ordering::Relaxed) {
                // Closing moves the log into the file and removes it.
                let mut repository =
                    Repository::open(&home.file(FILE), Durability::System).unwrap();
                tip = next(
                    &mut repository,
                    &mut store,
                    MAIN,
                    &[tip],
                    &[put(id, "More")],
                );
                if id % 5 == 0 {
                    repository.compact(&store, &[], 1 << 20).unwrap();
                    for old in repository.unreferenced().unwrap() {
                        fs::remove_file(old).unwrap();
                    }
                }
                id += 1;
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            id - 100
        });
        let done = Done(&is_done);
        let (mut before, mut answers) = (5, 0);
        for _ in 0..60 {
            let out = home.run(&["audit", FILE, "1000000"]);
            if out.status.success() {
                let said: Value = serde_json::from_slice(&out.stdout).unwrap();
                let now = said["revisions"].as_u64().unwrap();
                assert!(now >= before);
                (before, answers) = (now, answers + 1);
            } else {
                let said = String::from_utf8_lossy(&out.stderr);
                assert!(said.contains("keeps changing"), "{said}");
            }
        }
        drop(done);
        let published = writer.join().unwrap();
        println!("{answers} answers beside {published} publications");
        // It reads again if the writer came between, so a refusal is rare.
        assert!(answers > 55 && before > 5);
    });
}
