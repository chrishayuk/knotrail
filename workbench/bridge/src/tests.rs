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
    assert!(!Path::new(&third).exists());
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
