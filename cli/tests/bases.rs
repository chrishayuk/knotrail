#![allow(unexpected_cfgs)]
//! What an audit says of sessions whose graph was learned from a wrong result.
use knotrail::{compute::*, ordered2::Graph};
use serde_json::{json, Value};
use std::{path::Path, process::Command};

#[allow(dead_code)]
#[path = "../../tests/based/mod.rs"]
mod based;
#[allow(dead_code)]
#[path = "../../tests/learning/mod.rs"]
mod learning;
#[allow(dead_code)]
#[path = "../../tests/logged/mod.rs"]
mod logged;
#[path = "../../tests/saved/scratch.rs"]
mod scratch;

use based::*;

const ENOUGH: &str = "999";

fn audit(file: &Path, rest: &[&str]) -> Value {
    let mut tool = Command::new(env!("CARGO_BIN_EXE_knotrail"));
    let out = tool.arg("audit").arg(file).args(rest).output().unwrap();
    assert!(out.status.success(), "{out:?}");
    serde_json::from_slice(&out.stdout).unwrap()
}
/// What it says of one session, which is the same for one branch as for all.
fn base_of(desk: &Desk, session: &str) -> Value {
    let said = audit(&desk.file(), &[ENOUGH]);
    assert_eq!(
        audit(&desk.file(), &["base", ENOUGH])["bases"],
        said["bases"]
    );
    let all = said["bases"].as_array().unwrap();
    all.iter()
        .find(|one| one["session"] == session)
        .unwrap()
        .clone()
}
#[test]
fn the_audit_names_the_graph_the_session_and_the_refutation() {
    let mut desk = Desk::new();
    let tip = desk.mislead();
    desk.read_on(READER, tip);
    desk.read_on("other", desk.first);
    let whole = audit(&desk.file(), &[ENOUGH]);
    let names: Vec<&String> = whole.as_object().unwrap().keys().collect();
    assert_eq!(names, ["branches", "format", "revisions"]);

    desk.refute(FINDER);
    let hex = knotrail_cli::hex(tip);
    let wanted = |answer: &str| {
        json!({
            "session": READER,
            "base": answer,
            "commit": hex,
            "learned": hex,
            "learned_by": MISLED,
            "refuted": [{"session": FINDER, "receipts": 1}],
        })
    };
    let before = bytes(&desk.scratch.0);
    assert_eq!(base_of(&desk, READER), wanted("potentially affected"));
    let fine = json!({"session": "other", "base": "no known issue"});
    assert_eq!(base_of(&desk, "other"), fine);
    assert!(before == bytes(&desk.scratch.0), "something was written");
    desk.cure(MISLED);
    assert_eq!(base_of(&desk, READER), wanted("confirmed wrong"));
    assert_eq!(base_of(&desk, "other"), fine);
}
/// The histories of branches fit, and that of the graph that a session runs on does not.
#[test]
fn a_limit_of_the_audit_is_not_known() {
    let mut desk = Desk::new();
    desk.refute(FINDER);
    let graph = Graph::open(&desk.store, desk.first).unwrap();
    let mut right = Evolution::new(pupil(0), &graph, learning::LIMITS).unwrap();
    let sessions = desk.sessions.clone();
    sessions.begin_evolution(&desk.repo, &mut right).unwrap();
    for value in VALUES {
        observe(&mut desk, &mut right, value);
    }
    desk.save("right", &mut right);
    desk.read_on(READER, right.session().revision());
    let fine = json!({"session": READER, "base": "no known issue"});
    assert_eq!(base_of(&desk, READER), fine);
    let said = audit(&desk.file(), &["1"]);
    let not_known = json!({
        "session": READER,
        "base": "not known",
        "why": "there is more to look at than the limit allows",
    });
    let said = said["bases"].as_array().unwrap();
    assert!(said.contains(&not_known), "{said:?}");
}
/// v0.10.1 left results behind a refutation. The audit says so, and a command drops them if
/// somebody says that there is a copy.
#[test]
fn the_audit_and_a_command_are_for_results_that_nobody_vouches_for() {
    let scratch = scratch::Scratch::new();
    let file = scratch.0.join("graph");
    let from = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../tests/data/shared-0.10.1.db"
    );
    std::fs::copy(from, &file).unwrap();
    let said = audit(&file, &[ENOUGH]);
    // The same sentence as a refused save, which names the command as well as the call.
    assert_eq!(said["results"], tables::Failed::Suspect.to_string());
    let command = "knotrail forget-results";
    let sentence = said["results"].as_str().unwrap();
    assert!(sentence.contains(command) && sentence.contains("Sessions::forget_results"));

    // Without the flag it says what would go and what to type, and changes nothing.
    let forget = |rest: &[&str]| {
        let mut tool = Command::new(env!("CARGO_BIN_EXE_knotrail"));
        let tool = tool.arg("forget-results").arg(&file).args(rest);
        tool.output().unwrap()
    };
    let before = bytes(&scratch.0);
    for rest in [&[][..], &["--force"]] {
        let out = forget(rest);
        assert!(!out.status.success() && out.stdout.is_empty(), "{out:?}");
        assert!(bytes(&scratch.0) == before);
        if rest.is_empty() {
            let said = String::from_utf8_lossy(&out.stderr).into_owned();
            let typed = format!("{command} {} --i-have-a-copy", file.display());
            assert!(
                said.contains(&typed) && said.contains("copy the file"),
                "{said}"
            );
        }
    }
    let out = forget(&["--i-have-a-copy"]);
    assert!(out.status.success(), "{out:?}");
    let said: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(said["were_suspect"], true);
    assert!(said["dropped_bytes"].as_u64().unwrap() > 0, "{said}");
    assert!(audit(&file, &[ENOUGH]).get("results").is_none());
    // Again is no fault, and says that nothing was there.
    let said: Value = serde_json::from_slice(&forget(&["--i-have-a-copy"]).stdout).unwrap();
    assert_eq!(
        (&said["were_suspect"], &said["dropped_bytes"]),
        (&json!(false), &json!(0))
    );
}
