//! Make a graph, ask it, change it and go back, each in a process of its own.
use knotrail::ordered2::{commit, Body, Durability, Edit, Repository, Store, Value as Property};
use knotrail_cli::FORMAT;
use serde_json::{json, Value};
use std::{fs, path::PathBuf, process::Command};

const GRID: &str = "grid.db";
const MAIN: &str = "main";
const TRIAL: &str = "trial";
const FROM_ONE: &str = "MATCH (s {id:1})-[:FEEDS]->(t) RETURN t.id";
/// The graph of workbench/Fixtures/grid.ktr has the same state.
const STATE: &str = "2c6eb45452df60358e47a778555060e1777a7ed6482a6a5639740766b1591f83";
const FIRST: &str = "bf868066043d5d3aecc2e0987583e9463f8fc5ce7e036be860767fababc7382c";

struct Home(PathBuf);
impl Drop for Home {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
impl Home {
    fn new(test: &str) -> Self {
        let name = format!("knotrail-cli-{test}-{}", std::process::id());
        let home = std::env::temp_dir().join(name);
        fs::create_dir(&home).unwrap();
        Self(home)
    }
    fn run(&self, args: &[&str]) -> Result<Value, String> {
        let mut command = Command::new(env!("CARGO_BIN_EXE_knotrail"));
        let out = command.current_dir(&self.0).args(args).output().unwrap();
        let said = String::from_utf8(out.stderr).unwrap();
        if out.status.success() {
            assert_eq!(said, "");
            return Ok(serde_json::from_slice(&out.stdout).unwrap());
        }
        assert_eq!((out.status.code(), out.stdout), (Some(1), vec![]));
        Err(said)
    }
    fn ok(&self, args: &[&str]) -> Value {
        let said = self.run(args).unwrap();
        assert_eq!(said["format"], FORMAT);
        said
    }
    fn refuses(&self, args: &[&str], reason: &str) {
        let said = self.run(args).unwrap_err();
        assert!(said.contains(reason), "{args:?}: {said}");
    }
    fn targets(&self, at: &str) -> Value {
        self.ok(&["query", GRID, at, "4", FROM_ONE])["result"].clone()
    }
}

#[test]
fn a_change_is_a_commit_and_the_earlier_graph_stays() {
    let home = Home::new("change");
    let base = home.ok(&["demo", GRID]);
    let expected = json!({
        "commit": FIRST, "parents": [], "state": STATE, "occurrences": 12, "uses": 16,
        "branch": MAIN, "format": FORMAT,
    });
    assert_eq!(base, expected);
    home.refuses(&["demo", GRID], GRID);
    // An empty file can be somebody's.
    fs::write(home.0.join("empty"), "").unwrap();
    home.refuses(&["demo", "empty"], "empty is there already");
    assert!(fs::read(home.0.join("empty")).unwrap().is_empty());
    // A link that leads nowhere is a name that is taken, too.
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink("nowhere", home.0.join("link")).unwrap();
        home.refuses(&["demo", "link"], "link is there already");
        assert!(!home.0.join("nowhere").exists());
    }
    let edited = home.ok(&["repoint", GRID, MAIN, "1", "1", "5", MAIN]);
    let second = edited["commit"].as_str().unwrap();
    assert_eq!(edited["parents"], json!([FIRST]));
    assert_eq!(home.targets(MAIN), json!(["4", "5", "5"]));
    // Everything but the target of that slot is as before.
    let changed = home.ok(&["diff", GRID, FIRST, MAIN]);
    assert_eq!(changed["nodes"], json!([]));
    let [edge] = &changed["edges"].as_array().unwrap()[..] else {
        panic!("{changed}");
    };
    let mut before = edge["before"].clone();
    assert_eq!(
        (&before["slot"], &before["target"]),
        (&json!(1), &json!("4"))
    );
    before["target"] = json!("5");
    assert_eq!(before, edge["after"]);

    // The first commit answers as before, by any case and by its first digits.
    assert_eq!(home.targets(&FIRST.to_uppercase()), json!(["4", "4", "5"]));
    assert_eq!(home.ok(&["verify", GRID, FIRST])["state"], STATE);
    // It gets a branch when something continues it.
    let trial = home.ok(&["repoint", GRID, FIRST, "1", "0", "5", TRIAL]);
    assert_eq!(trial["parents"], json!([FIRST]));
    assert_eq!(home.targets(TRIAL), json!(["5", "4", "5"]));
    assert_eq!(home.targets(MAIN), json!(["4", "5", "5"]));
    // Back to where the first one was gives an equal graph as a new commit.
    let back = home.ok(&["repoint", GRID, MAIN, "1", "1", "4", MAIN]);
    assert_eq!(
        (&back["state"], &back["parents"]),
        (&json!(STATE), &json!([second]))
    );
    assert_ne!(back["commit"], FIRST);
    assert_eq!(home.ok(&["audit", GRID, "4"])["revisions"], 4);
}
#[test]
fn a_refused_change_publishes_nothing() {
    let home = Home::new("refused");
    home.ok(&["demo", GRID]);
    home.ok(&["repoint", GRID, MAIN, "1", "1", "5", MAIN]);
    let before = home.ok(&["inspect", GRID]);
    for (args, reason) in [
        (["1", "1", "5", TRIAL], "nothing would change"),
        (["1", "3", "5", TRIAL], "there is no slot 3"),
        (["9", "0", "5", TRIAL], "has 0 uses"),
        (["77", "0", "5", TRIAL], "there is no occurrence 77"),
        (["1", "1", "77", TRIAL], "there is no occurrence 77"),
        (["1", "-1", "4", TRIAL], "expected a slot"),
        (["one", "1", "4", TRIAL], "expected an ID"),
    ] {
        let [source, slot, target, branch] = args;
        home.refuses(
            &["repoint", GRID, MAIN, source, slot, target, branch],
            reason,
        );
    }
    for branch in ["", " ", FIRST] {
        let call = ["repoint", GRID, MAIN, "1", "0", "5", branch];
        home.refuses(&call, "a branch cannot be called");
    }
    // The branch has gone on from there.
    let earlier = ["repoint", GRID, FIRST, "1", "0", "5", MAIN];
    home.refuses(&earlier, "branch main is at commit");
    home.refuses(
        &["repoint", GRID, "nothing", "1", "0", "5", MAIN],
        "no branch or commit",
    );
    assert_eq!(home.ok(&["inspect", GRID]), before);
}
#[test]
fn a_query_says_which_bound_refused_it() {
    let home = Home::new("query");
    home.ok(&["demo", GRID]);
    let said = home.ok(&["query", GRID, MAIN, "4", FROM_ONE]);
    let expected = json!({
        "commit": FIRST, "query": FROM_ONE, "visits": 4, "reads": 3,
        "result": ["4", "4", "5"], "format": FORMAT,
    });
    assert_eq!(said, expected);
    let nodes = "MATCH (a {id:1})-[:FEEDS]->(b {id:5}) RETURN b";
    let node = json!({
        "id": "5", "label": "Switch", "origin": "5",
        "properties": [{"name": "value", "type": "int", "value": "50"}],
    });
    assert_eq!(
        home.ok(&["query", GRID, MAIN, "9", nodes])["result"],
        json!([node])
    );
    let ask = |visits: &str, text: &str, reason: &str| {
        home.refuses(&["query", GRID, MAIN, visits, text], reason);
    };
    ask("3", FROM_ONE, "needs more than 3 visits");
    ask("100001", FROM_ONE, "at most 100000 visits");
    ask("many", FROM_ONE, "expected a number of visits");
    ask("4", &" ".repeat(5000), "longer than 4096 bytes");
    ask(
        "4",
        "MATCH (a)-[:R*1..17]->(b) RETURN b",
        "more than 16 hops",
    );
    let large = "MATCH (a {id:18446744073709551616})-[:R]->(b) RETURN b";
    ask("4", large, "a number over");
    ask("4", "MATCH (a) RETURN a", "not in the supported subset");
}
#[test]
fn a_page_holds_the_graph_of_its_commit() {
    let home = Home::new("view");
    home.ok(&["demo", GRID]);
    home.ok(&["repoint", GRID, MAIN, "1", "1", "5", MAIN]);
    let view = ["view", GRID, FIRST, "view.html"];
    let said = home.ok(&view);
    let page = fs::read_to_string(home.0.join("view.html")).unwrap();
    let (_, data) = page.split_once(r#"id="snapshotData">"#).unwrap();
    let (data, _) = data.split_once("</script>").unwrap();
    let data: Value = serde_json::from_str(data).unwrap();
    assert_eq!(data["commit"], FIRST);
    assert_eq!(data["parents"], said["parents"]);
    let nodes = data["nodes"].as_array().unwrap();
    assert_eq!(nodes.len(), 12);
    for node in nodes {
        let id = node["id"].as_str().unwrap();
        let shown = home.ok(&["show", GRID, FIRST, id]);
        assert_eq!(node["edges"], shown["reads"]);
        for field in ["label", "origin", "properties"] {
            assert_eq!(node[field], shown[field]);
        }
    }
    // It never replaces a file.
    home.refuses(&view, "view.html cannot be written");
}
#[test]
fn a_text_cannot_end_the_script_of_the_page() {
    let home = Home::new("page");
    let text = "</script><script>alert(1)</script>";
    let body = Body::new("node", 1, &[("text", Property::Text(text))]).unwrap();
    let first = commit(&Store::new(), &[], &[Edit::PutNode(1, body)]).unwrap();
    let mut repository = Repository::create(&home.0.join(GRID), Durability::Device).unwrap();
    repository.publish(MAIN, &first, &[]).unwrap();
    drop(repository);
    home.ok(&["view", GRID, MAIN, "page.html"]);
    let page = fs::read_to_string(home.0.join("page.html")).unwrap();
    assert!(!page.contains(text));
    let (_, data) = page.split_once(r#"id="snapshotData">"#).unwrap();
    let (data, _) = data.split_once("</script>").unwrap();
    let data: Value = serde_json::from_str(data).unwrap();
    assert_eq!(data["nodes"][0]["properties"][0]["value"], text);
}
