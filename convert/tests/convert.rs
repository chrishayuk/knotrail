//! Old files against what the converter makes of them, and against what version
//! 0.8.0 of the command line answered about them.
use knotrail::{
    ordered2::{audit, compact, Graph, Repository, Store, Verify},
    pin, Pin,
};
use knotrail_old::{journal::Journal, ordered2 as before, snapshot::Snapshot};
use knotrail_cli::{answer, hex, CAP};
use serde_json::{json, Value};
use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
};

const MAIN: &str = "main";
const NEW: &str = "graph.commits";
/// The kind of the notes, which others look up by this name.
const CONVERTED: &str = "converted.ordered1";
/// Written by v0.8.0 from the same files.
const RECORDED: &str = include_str!("data/ordered1-0.8.0.json");

struct Home(PathBuf);
impl Drop for Home {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
impl Home {
    fn new(test: &str) -> Self {
        let name = format!("knotrail-convert-{test}-{}", std::process::id());
        let home = std::env::temp_dir().join(name);
        fs::create_dir(&home).unwrap();
        Self(home)
    }
    fn run(&self, args: &[&str]) -> Output {
        let mut command = Command::new(env!("CARGO_BIN_EXE_knotrail-convert"));
        command.current_dir(&self.0).args(args).output().unwrap()
    }
    fn ok(&self, args: &[&str]) -> Value {
        let out = self.run(args);
        let reason = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "{args:?}: {reason}");
        serde_json::from_slice(&out.stdout).unwrap()
    }
    /// Refused in words, and nothing was written.
    fn refuses(&self, args: &[&str], reason: &str) {
        let before = self.names();
        let out = self.run(args);
        let said = String::from_utf8_lossy(&out.stderr);
        assert_eq!(out.status.code(), Some(1), "{args:?}");
        assert!(
            out.stdout.is_empty() && said.contains(reason),
            "{args:?}: {said}"
        );
        assert_eq!(self.names(), before);
    }
    fn names(&self) -> Vec<PathBuf> {
        let files = fs::read_dir(&self.0).unwrap();
        let mut names: Vec<_> = files.map(|file| file.unwrap().path()).collect();
        names.sort();
        names
    }
    fn open(&self, name: &str) -> (Store<'static>, Pin) {
        let read = Repository::look(&self.0.join(name), |repository| {
            Ok((repository.load(Verify::Now)?, repository.head(MAIN)?))
        });
        let (store, tip) = read.unwrap();
        (store, tip.unwrap())
    }
}
/// The snapshot that the version which wrote ordered1 makes of a commit, from
/// the bytes of the commits as this version stores them.
fn export(store: &Store<'_>, commit: Pin, parent: Pin) -> Vec<u8> {
    let packed = compact(store, &[commit], 9).unwrap();
    let mut old = before::Store::new();
    old.attach(packed.bytes(), packed.pin(), before::Verify::Now)
        .unwrap();
    let graph = before::Graph::open(&old, commit).unwrap();
    before::export(&graph, parent, CAP).unwrap()
}
fn fixture(name: &str) -> Vec<u8> {
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("../workbench/Fixtures");
    fs::read(fixtures.join(name)).unwrap()
}

#[test]
fn queries_answer_as_version_0_8_0_did() {
    let recorded: Value = serde_json::from_str(RECORDED).unwrap();
    for old in recorded.as_array().unwrap() {
        let home = Home::new("recorded");
        let name = old["file"].as_str().unwrap();
        fs::write(home.0.join(name), fixture(name)).unwrap();
        let made = home.ok(&[name, NEW]);
        assert_eq!(made["revisions"][0]["root"], old["inspect"]["root"]);
        let (store, tip) = home.open(NEW);
        let graph = Graph::open(&store, tip).unwrap();
        let found = answer::summary(&graph).unwrap();
        assert_eq!(found["occurrences"], old["inspect"]["nodes"]);
        assert_eq!(found["uses"], old["inspect"]["edges"]);
        for old in old["queries"].as_array().unwrap() {
            let text = old["query"].as_str().unwrap();
            let visits = old["visits"].as_u64().unwrap();
            let new = answer::query(&graph, &visits.to_string(), text).unwrap();
            assert_eq!(new["visits"], visits);
            let mut result = old["result"].clone();
            for node in result.as_array_mut().into_iter().flatten() {
                // What was the one value of a node is a property now.
                if let Some(value) = node.as_object_mut().and_then(|node| node.remove("value")) {
                    node["properties"] = json!([{"name": "value", "type": "int", "value": value}]);
                }
            }
            assert_eq!(new["result"], result, "{text}");
            let refused = answer::query(&graph, &(visits - 1).to_string(), text);
            let reason = format!("the query needs more than {} visits", visits - 1);
            assert_eq!(refused, Err(reason), "{text}");
        }
    }
}
#[test]
fn a_journal_becomes_one_commit_for_each_revision() {
    let home = Home::new("journal");
    let first = fixture("grid.ktr");
    let root = pin(&first);
    let graph = Snapshot::open(&first, root, CAP).unwrap();
    let second = graph.repoint(1, 1, 5, CAP).unwrap();
    let (a, b) = (hex(root), hex(pin(&second)));
    let file = home.0.join("journal");
    let mut journal = Journal::open(&file, CAP).unwrap();
    journal.publish(Pin::default(), &first).unwrap();
    journal.publish(root, &second).unwrap();
    drop(journal);
    let before = fs::read(&file).unwrap();

    let made = home.ok(&["journal", NEW]);
    let roots: Vec<_> = made["revisions"].as_array().unwrap().iter().collect();
    assert_eq!(
        (&roots[0]["root"], &roots[1]["root"]),
        (&json!(a), &json!(b))
    );
    assert_eq!(roots.len(), 2);
    let (store, tip) = home.open(NEW);
    assert_eq!(roots[1]["commit"], hex(tip));
    audit(&store, tip).unwrap();
    let graph = Graph::open(&store, tip).unwrap();
    assert!(export(&store, tip, root) == second);
    let earlier = graph.parents().unwrap()[0];
    // The old roots are kept beside the commits.
    let notes = Repository::look(&home.0.join(NEW), |repository| repository.notes(CONVERTED));
    let became = [[root, earlier].concat(), [pin(&second), tip].concat()];
    assert_eq!(notes.unwrap(), became);
    assert!(export(&store, earlier, Pin::default()) == first);

    // Up to an earlier root, which may be written in upper case.
    let made = home.ok(&["journal", "earlier", &a.to_uppercase()]);
    assert_eq!(
        made["revisions"],
        json!([{"root": a, "commit": roots[0]["commit"]}])
    );
    // The second revision as a file of its own begins a history.
    fs::write(home.0.join("alone.ktr"), &second).unwrap();
    let made = home.ok(&["alone.ktr", "alone"]);
    assert_eq!(made["revisions"].as_array().unwrap().len(), 1);
    assert_eq!(made["revisions"][0]["parent_left_out"], a);
    let (store, tip) = home.open("alone");
    let alone = Graph::open(&store, tip).unwrap();
    assert_eq!(alone.state(), graph.state());

    home.refuses(&["journal", NEW], "must not exist");
    home.refuses(&["journal", "other", &"0".repeat(64)], "cannot be read");
    home.refuses(&["alone.ktr", "other", &a], "not the one expected");
    home.refuses(&["journal", "other", "12ab"], "64 hexadecimal digits");
    assert_eq!(fs::read(&file).unwrap(), before);
}
#[test]
fn other_files_are_refused_and_nothing_is_left() {
    let home = Home::new("foreign");
    let good = fixture("grid.ktr");
    fs::write(home.0.join("cut.ktr"), &good[..good.len() - 1]).unwrap();
    fs::write(home.0.join("text"), "hello").unwrap();
    fs::write(home.0.join("empty"), "").unwrap();
    fs::write(home.0.join("grid.ktr"), &good).unwrap();
    home.ok(&["grid.ktr", NEW]);
    for file in ["text", "empty", NEW] {
        home.refuses(&[file, "other"], "is no ordered1 snapshot or journal");
    }
    home.refuses(&["typo", "other"], "there is no file typo");
    home.refuses(&["cut.ktr", "other"], "malformed");
    home.refuses(&["cut.ktr"], "FILE NEW_REPOSITORY");
}
