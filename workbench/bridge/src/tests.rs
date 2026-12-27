use super::*;
use std::{fs, path::PathBuf};

const FEEDS: &str = "MATCH (s {id:1})-[:FEEDS]->(t) RETURN t.id";

struct Home(PathBuf);
impl Drop for Home {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
impl Home {
    fn new(test: &str) -> Self {
        let name = format!("knotrail-bridge-{test}-{}", std::process::id());
        let home = std::env::temp_dir().join(name);
        fs::create_dir(&home).unwrap();
        Self(home)
    }
    fn path(&self, name: &str) -> String {
        self.0.join(name).to_str().unwrap().into()
    }
}
impl KtSession {
    /// A request about what is shown.
    fn ask(&mut self, mut q: Value) -> Result<Value> {
        q["commit"] = json!(hex(self.history[self.active]));
        self.call(&q)
    }
    fn repoint(&mut self, slot: &str, target: &str) -> Result<Value> {
        self.ask(json!({"op": "edit", "source": "1", "slot": slot, "target": target}))
    }
}

#[test]
fn an_edited_repository_is_saved_as_a_new_one_and_the_old_one_stays() {
    let home = Home::new("save");
    let (first, second) = (home.path("first"), home.path("second"));
    let mut session = KtSession::demo().unwrap();
    session.ask(json!({"op": "save", "path": first})).unwrap();
    let kept = fs::read(&first).unwrap();

    let mut session = KtSession::demo().unwrap();
    session.call(&json!({"op": "open", "path": first})).unwrap();
    let edited = session.repoint("1", "5").unwrap();
    let last = edited["graph"]["commit"].clone();
    assert_eq!(edited["graph"]["parents"], json!([edited["commits"][0]]));
    // An earlier commit is shown, and all of them are saved.
    session.ask(json!({"op": "select", "index": "0"})).unwrap();
    assert!(session.repoint("1", "5").is_err());
    session.ask(json!({"op": "save", "path": second})).unwrap();
    let saved = KtSession::open(&second, None).unwrap().state().unwrap();
    assert_eq!(saved["commits"], edited["commits"]);
    assert_eq!(saved["graph"]["commit"], last);
    assert_eq!(fs::read(&first).unwrap(), kept);
    assert!(session.ask(json!({"op": "save", "path": second})).is_err());

    // Somebody else goes on from the first commit.
    let other = Repoint {
        source: "1",
        slot: "0",
        target: "5",
    };
    other.publish(&first, MAIN, MAIN).unwrap();
    let third = home.path("third");
    let refused = session.ask(json!({"op": "save", "path": third}));
    assert!(refused.unwrap_err().contains("has moved"));
    // The same if nothing was edited: the copy would not be what is shown.
    let mut looking = KtSession::open(&first, None).unwrap();
    let again = Repoint {
        target: "4",
        ..other
    };
    again.publish(&first, MAIN, MAIN).unwrap();
    let refused = looking.ask(json!({"op": "save", "path": third}));
    assert!(refused.unwrap_err().contains("has moved"));
    assert!(!Path::new(&third).exists());
}
#[test]
fn the_example_is_never_saved_over_a_file() {
    let home = Home::new("over");
    let file = home.path("empty");
    fs::write(&file, "").unwrap();
    let mut session = KtSession::demo().unwrap();
    let refused = session.ask(json!({"op": "save", "path": file}));
    assert!(refused.unwrap_err().contains("is there already"));
    assert!(fs::read(&file).unwrap().is_empty());
}
#[test]
fn edits_are_saved_on_the_branch_that_is_shown() {
    let home = Home::new("other-branch");
    let (file, saved) = (home.path("graph"), home.path("saved"));
    let mut session = KtSession::demo().unwrap();
    session.ask(json!({"op": "save", "path": file})).unwrap();
    let first = hex(session.history[0]);
    let trial = Repoint {
        source: "1",
        slot: "1",
        target: "5",
    };
    trial.publish(&file, MAIN, "trial").unwrap();
    let mut session = KtSession::open(&file, Some("trial")).unwrap();
    let edited = session.repoint("1", "4").unwrap();
    session.ask(json!({"op": "save", "path": saved})).unwrap();
    let tip = |branch| {
        let state = KtSession::open(&saved, Some(branch)).unwrap().state();
        state.unwrap()["graph"]["commit"].clone()
    };
    assert_eq!(tip("trial"), edited["graph"]["commit"]);
    assert_eq!(tip(MAIN), json!(first));
}
#[test]
fn a_trace_multiplies_the_weights_and_names_what_is_missing() {
    let mut session = KtSession::demo().unwrap();
    let said = session.ask(json!({"op": "trace", "source": "3"})).unwrap();
    let lines = said["lines"].as_array().unwrap();
    let ends = |weight: &str| {
        let of = |line: &&Value| line.as_str().unwrap().ends_with(weight);
        lines.iter().filter(of).count()
    };
    // Slot 0 counts whole and slot 1 half, over one hop or two.
    assert_eq!((ends("× 1"), ends("× 0.5"), ends("× 0.25")), (2, 3, 1));
    let missing = session.ask(json!({"op": "trace", "source": "77"}));
    assert!(missing.unwrap_err().contains("there is no occurrence 77"));
}
#[test]
fn a_history_that_is_too_long_is_refused_and_not_cut() {
    let home = Home::new("long");
    let file = home.path("graph");
    let mut session = KtSession::demo().unwrap();
    session.ask(json!({"op": "save", "path": file})).unwrap();
    for commit in 1..=HISTORY {
        let target = if commit % 2 == 1 { "5" } else { "4" };
        let edit = Repoint {
            source: "1",
            slot: "1",
            target,
        };
        edit.publish(&file, MAIN, MAIN).unwrap();
        let opened = KtSession::open(&file, None);
        assert_eq!(opened.is_ok(), commit < HISTORY, "{commit}");
    }
}
#[test]
fn a_session_that_is_not_there_is_refused() {
    let request = CString::new(r#"{"op":"state"}"#).unwrap();
    let said = unsafe { kt_request(std::ptr::null_mut(), request.as_ptr()) };
    let text = unsafe { CStr::from_ptr(said) }.to_str().unwrap().to_owned();
    unsafe { kt_free(said) };
    assert!(text.contains("there is no request"), "{text}");
}
#[test]
fn a_refused_file_leaves_what_is_shown() {
    let home = Home::new("refused");
    let mut session = KtSession::demo().unwrap();
    session.repoint("1", "5").unwrap();
    let shown = session.state().unwrap();
    let old = concat!(env!("CARGO_MANIFEST_DIR"), "/../Fixtures/grid.ktr");
    for (file, reason) in [
        (old, "knotrail-convert"),
        (&home.path("typo"), "there is no file"),
    ] {
        let refused = session.call(&json!({"op": "open", "path": file}));
        assert!(refused.unwrap_err().contains(reason));
        assert_eq!(session.state().unwrap(), shown);
    }
}
#[test]
fn every_branch_can_be_shown() {
    let home = Home::new("branches");
    let file = home.path("graph");
    let mut session = KtSession::demo().unwrap();
    session.ask(json!({"op": "save", "path": file})).unwrap();
    let edit = Repoint {
        source: "1",
        slot: "1",
        target: "5",
    };
    let made = edit.publish(&file, MAIN, "trial").unwrap();
    let opened = session.call(&json!({"op": "open", "path": file})).unwrap();
    assert_eq!(
        (&opened["branch"], &opened["branches"]),
        (&json!(MAIN), &json!([MAIN, "trial"]))
    );
    let trial = session
        .ask(json!({"op": "branch", "name": "trial"}))
        .unwrap();
    assert_eq!(trial["graph"]["commit"], made["commit"]);
    assert_eq!(trial["commits"].as_array().unwrap().len(), 2);
    assert!(session
        .ask(json!({"op": "branch", "name": "none"}))
        .is_err());
    assert_eq!(session.state().unwrap(), trial);
}
#[test]
fn a_query_is_answered_as_on_the_command_line() {
    let mut session = KtSession::demo().unwrap();
    let commit = hex(session.history[0]).to_uppercase();
    let mut q = json!({"op": "query", "commit": commit, "visits": "4", "text": FEEDS});
    let said = session.call(&q).unwrap();
    let graph = small(&session.store, session.history[0]).unwrap();
    assert_eq!(said, answer::query(&graph, "4", FEEDS).unwrap());
    assert_eq!(said["result"], json!(["4", "4", "5"]));
    q["visits"] = json!("3");
    let refused = session.call(&q).unwrap_err();
    assert_eq!(refused, "the query needs more than 3 visits");
    q["commit"] = json!("0".repeat(64));
    assert_eq!(session.call(&q).unwrap_err(), "another commit is shown now");
}
#[test]
fn changes_name_the_use_and_a_cycle_has_no_columns() {
    let mut session = KtSession::demo().unwrap();
    session.repoint("1", "5").unwrap();
    let changes = session.ask(json!({"op": "changes", "index": "0"})).unwrap();
    let line = "Use 2   #1 [1] → #4 • port 1 × 0.5 • FEEDS • origin 1  ⇒  \
                #1 [1] → #5 • port 1 × 0.5 • FEEDS • origin 1";
    assert_eq!(changes["lines"], json!([line]));
    let again = session.repoint("1", "5").unwrap_err();
    assert!(again.contains("nothing would change"));
    let cyclic = session.ask(json!({"op": "edit", "source": "4", "slot": "0", "target": "1"}));
    assert_eq!(cyclic.unwrap()["graph"]["columns"], json!([]));
}
#[test]
fn a_copy_with_a_later_commit_is_refused() {
    let home = Home::new("between");
    let (file, saved) = (home.path("graph"), home.path("saved"));
    let mut session = KtSession::demo().unwrap();
    session.ask(json!({"op": "save", "path": file})).unwrap();
    // As if this were published after the first look and before the copy.
    let between = Repoint {
        source: "1",
        slot: "1",
        target: "5",
    };
    between.publish(&file, MAIN, MAIN).unwrap();
    let from = Repository::open(Path::new(&file), Durability::Device).unwrap();
    let refused = copied(&from, Path::new(&saved), MAIN, session.history[0]);
    assert!(refused.err().unwrap().contains("moved while it was saved"));
}
