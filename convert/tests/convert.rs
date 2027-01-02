//! Old files against what the converter makes of them, and against what version
//! 0.8.0 of the command line answered about them.
use knotrail::{
    ordered2::{audit, compact, Graph, Repository, Store, Verify},
    pin, Pin,
};
use knotrail_cli::{answer, hex, CAP};
use knotrail_old::{journal::Journal, ordered2 as before, snapshot::Snapshot};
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
/// Written by the released version 0.8.0 and by nothing of this tree. See
/// data/journal-0.8.0.md.
const WRITTEN: &[u8] = include_bytes!("data/journal-0.8.0.db");
const ROOTS: [&str; 6] = [
    "23c9fa7538d69c26b0606a3bcd3d741f8b8b09c7e913bf6611dae8a7529a101d",
    "1f4114fe0a4154fef258e90117bac49528e44afefdbc083cd251a5471aff9a05",
    "d6e96efd900b97df1cb0a73fcdd80c254c68a148fa97da4cbbaefb13d8971547",
    "76836f9a40f4d856c5bf7b02bf3baf9d96802f1de842a7b4e94fc5450f88126e",
    "6c6403af5f9df0360f5ff3d495ff9b05602db3874f0a04656943cd9b6d0ef483",
    "a5375e585706b4b545bce2fe893b2c2588d8b6a765583adb6e167f19136bc74d",
];
fn digest(text: &str) -> Pin {
    let mut pin = Pin::default();
    for (at, byte) in pin.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&text[2 * at..2 * at + 2], 16).unwrap();
    }
    pin
}
#[test]
fn a_journal_that_version_0_8_0_wrote_is_carried_over() {
    let home = Home::new("written");
    let file = home.0.join("journal");
    fs::write(&file, WRITTEN).unwrap();
    let made = home.ok(&["journal", NEW]);
    let revisions = made["revisions"].as_array().unwrap();
    let roots: Vec<_> = revisions
        .iter()
        .map(|r| r["root"].as_str().unwrap())
        .collect();
    assert_eq!(roots, ROOTS);
    let (store, tip) = home.open(NEW);
    assert_eq!(revisions[5]["commit"], hex(tip));
    // Nodes 1, 2, 4, 5 and 9 are left, with seven uses.
    assert_eq!(audit(&store, tip), Ok((5, 7)));
    // Every commit gives the bytes that the journal holds for its revision.
    let journal = Journal::read_only(&file, CAP).unwrap();
    let mut parent = Pin::default();
    for revision in revisions {
        let root = digest(revision["root"].as_str().unwrap());
        let commit = digest(revision["commit"].as_str().unwrap());
        assert!(export(&store, commit, parent) == journal.read(root).unwrap());
        parent = root;
    }
    drop(journal);
    // The last use that is left of two equal ones is still told apart by its ID.
    let graph = Graph::open(&store, tip).unwrap();
    let ids = |owner| -> Vec<_> {
        graph
            .row(owner)
            .unwrap()
            .uses()
            .iter()
            .map(|u| u.id)
            .collect()
    };
    assert_eq!(ids(9).len(), 2);
    assert_ne!(ids(9)[0], ids(9)[1]);
    assert_eq!(fs::read(&file).unwrap(), WRITTEN);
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
