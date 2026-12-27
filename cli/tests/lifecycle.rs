use knotrail::ordered2::{Durability, Repository};
use knotrail_cli::hex;
use serde_json::{json, Value};
use std::{fs, process::Command};

#[test]
fn edit_verify_publish_restore_and_inspect() {
    let home = std::env::temp_dir().join(format!("knotrail-cli-{}", std::process::id()));
    fs::create_dir(&home).unwrap();
    let run = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_knotrail"))
            .current_dir(&home)
            .args(args)
            .output()
            .unwrap()
    };
    let ok = |args: &[&str]| -> Value {
        let out = run(args);
        assert!(
            out.status.success(),
            "{args:?} {}",
            String::from_utf8_lossy(&out.stderr)
        );
        serde_json::from_slice(&out.stdout).unwrap()
    };
    let fail = |args: &[&str], reason: &str| {
        let out = run(args);
        assert_eq!(out.status.code(), Some(1));
        assert!(out.stdout.is_empty());
        assert!(String::from_utf8_lossy(&out.stderr).contains(reason));
    };
    let base = ok(&["demo", "grid"]);
    let a = base["root"].as_str().unwrap();
    assert_eq!(
        a,
        "7a39d372347530a61260636f63fe9b30c648cd2ba425171c66274313d4657a77"
    );
    fail(&["demo", "grid"], "AlreadyExists");
    assert_eq!(ok(&["inspect", "grid"]), base);
    assert_eq!(ok(&["verify", "grid", a]), base);
    let q = "MATCH (s {id:1})-[:FEEDS]->(t) RETURN t.id";
    fail(&["query", "grid", "3", q], "Limit");
    assert_eq!(
        ok(&["query", "grid", "4", q])["result"],
        json!(["4", "4", "5"])
    );
    assert_eq!(ok(&["view", "grid", "view.html"]), base);
    let html = fs::read_to_string(home.join("view.html")).unwrap();
    assert!(html.contains(a) && !html.contains("__KNOTRAIL_DATA__"));
    let edit = ok(&["repoint", "grid", a, "1", "1", "5", "new"]);
    let b = edit["root"].as_str().unwrap();
    assert_eq!(edit["parent"], a);
    assert_eq!(
        ok(&["query", "new", "4", q])["result"],
        json!(["4", "5", "5"])
    );
    fail(&["verify", "new", a], "Stale");
    ok(&["publish", "changes", "grid", "genesis"]);
    ok(&["publish", "changes", "new", a]);
    fail(&["publish", "changes", "new", a], "Stale");
    // A refusal makes no journal, whether it never was one or cannot begin one.
    fail(&["publish", "mistyped", "new", a], "missing journal");
    fail(
        &["publish", "mistyped", "new", "genesis"],
        "parent mismatch",
    );
    fail(&["publish", "mistyped", "view.html", "genesis"], "");
    assert!(!home.join("mistyped").exists());
    fail(&["audit", "changes", b, "1"], "Limit");
    assert_eq!(ok(&["audit", "changes", b, "2"])["revisions"], 2);
    let carried = ok(&["migrate", "changes", b, "commits"]);
    let revisions = carried["revisions"].as_array().unwrap();
    let roots: Vec<_> = revisions.iter().map(|r| &r["root"]).collect();
    assert_eq!(roots, [a, b]);
    let tip = Repository::open(&home.join("commits"), Durability::Device)
        .unwrap()
        .head("main");
    assert_eq!(revisions[1]["commit"], hex(tip.unwrap().unwrap()));
    fail(&["migrate", "changes", b, "commits"], "must not exist");
    fail(&["migrate", "changes", &"0".repeat(64), "other"], "Invalid");
    let is_left = |name: &str| name.starts_with("other") || name.contains("partial");
    let mut names = fs::read_dir(&home).unwrap().map(|f| f.unwrap().file_name());
    assert!(!names.any(|name| is_left(name.to_str().unwrap())));
    assert_eq!(ok(&["restore", "changes", a, "old"]), base);
    assert_eq!(
        fs::read(home.join("old")).unwrap(),
        fs::read(home.join("grid")).unwrap()
    );
    fs::remove_dir_all(home).unwrap();
}
