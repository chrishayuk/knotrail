//! Conclusions that rest on absence, what-ifs and the way back.
mod client;
use client::{names, Client, Scratch};
use serde_json::{json, Value};

/// Ada is blamed if she was there and nobody gave her an alibi.
fn case() -> Value {
    json!({"graph": "case", "operations": [
        {"name": "there", "does": "input"},
        {"name": "alibi", "does": "input"},
        {"name": "unexplained", "does": "none", "reads": ["alibi"]},
        {"name": "blamed", "does": "at_least", "needed": 2, "reads": ["there", "unexplained"]}
    ]})
}
fn started(root: &Scratch) -> Client {
    let mut client = Client::new(root);
    client.call("graph_create", case()).unwrap();
    client
}
fn observe(client: &mut Client, values: Value) -> Value {
    let news = json!({"graph": "case", "values": values});
    client.call("graph_observe", news).unwrap()
}
fn blamed(client: &mut Client) -> Value {
    let status = client.call("graph_status", json!({"graph": "case"}));
    status.unwrap()["values"]["blamed"].clone()
}
fn at(tool: &str, client: &mut Client, name: &str, tick: u64) -> Result<Value, String> {
    let place = json!({"graph": "case", "name": name, "tick": tick});
    client.call(tool, place)
}
#[test]
fn a_conclusion_rests_on_absence_until_something_appears() {
    let root = Scratch::new();
    let mut client = started(&root);
    let status = observe(&mut client, json!({"there": 1}));
    // The alibi waits, and what rests on its absence does not.
    assert_eq!(status["waiting_for"], json!({"alibi": ["alibi"]}));
    assert_eq!(status["values"]["unexplained"], 1.0);
    assert_eq!(status["values"]["blamed"], 1.0);

    let status = observe(&mut client, json!({"alibi": 0}));
    assert_eq!(status["values"]["blamed"], 1.0);
    let status = observe(&mut client, json!({"alibi": 1}));
    assert_eq!(status["values"]["blamed"], 0.0);
    at("graph_withdraw", &mut client, "alibi", 2).unwrap();
    assert_eq!(blamed(&mut client), 1.0);
    let check = client.call("graph_check", json!({"graph": "case"}));
    assert_eq!(check.unwrap()["mismatches"], json!([]));
}
#[test]
fn what_is_supposed_leaves_no_trace() {
    let root = Scratch::new();
    let mut client = started(&root);
    observe(&mut client, json!({"there": 1}));
    let status = |client: &mut Client| client.call("graph_status", json!({"graph": "case"}));
    let before = status(&mut client).unwrap();

    let changes = json!([{"does": "observe", "name": "alibi", "value": 1}]);
    let what_if = json!({"graph": "case", "changes": changes});
    let report = client.call("graph_suppose", what_if).unwrap();
    // Nothing else, such as a number of ticks that are gone afterwards.
    assert_eq!(report.as_object().unwrap().len(), 1);
    assert_eq!(
        names(&report["changed"]),
        ["alibi", "blamed", "unexplained"]
    );
    let changed = report["changed"].as_array().unwrap();
    let blamed = changed.iter().find(|o| o["name"] == "blamed").unwrap();
    assert_eq!(blamed["before"]["value"], 1.0);
    assert_eq!(blamed["after"]["value"], 0.0);
    assert_eq!(status(&mut client).unwrap(), before);

    // One change can build on another, and together they can cancel out.
    let changes = json!([
        {"does": "observe", "name": "alibi", "value": 1},
        {"does": "correct", "name": "there", "tick": 0, "value": 0},
        {"does": "restore", "name": "there", "tick": 0},
        {"does": "withdraw", "name": "alibi", "tick": 1}
    ]);
    let what_if = json!({"graph": "case", "changes": changes});
    let report = client.call("graph_suppose", what_if).unwrap();
    assert_eq!(report["changed"], json!([]));
    assert_eq!(status(&mut client).unwrap(), before);
    client.close();
    assert_eq!(status(&mut Client::new(&root)).unwrap(), before);
}
#[test]
fn a_what_if_that_is_refused_changes_nothing() {
    let root = Scratch::new();
    let mut client = started(&root);
    observe(&mut client, json!({"there": 1}));
    let good = json!({"does": "observe", "name": "alibi", "value": 1});
    let too_many = vec![good.clone(); 65];
    for changes in [
        json!([]),
        json!(too_many),
        json!([good, {"does": "withdraw", "name": "alibi", "tick": 0}]),
        json!([good, {"does": "observe", "name": "blamed", "value": 1}]),
        json!([{"does": "observe", "name": "alibi", "value": 1, "tick": 0}]),
        json!([{"does": "withdraw", "name": "there"}]),
        json!([{"does": "erase", "name": "there"}]),
        json!("alibi"),
    ] {
        let what_if = json!({"graph": "case", "changes": changes});
        client.call("graph_suppose", what_if).unwrap_err();
    }
    assert_eq!(blamed(&mut client), 1.0);
}
#[test]
fn a_correction_and_a_withdrawal_can_be_taken_back() {
    let root = Scratch::new();
    let mut client = started(&root);
    observe(&mut client, json!({"there": 1}));
    let wrong = json!({"graph": "case", "name": "there", "tick": 0, "value": 0});
    client.call("graph_correct", wrong).unwrap();
    assert_eq!(blamed(&mut client), 0.0);
    at("graph_restore", &mut client, "there", 0).unwrap();
    assert_eq!(blamed(&mut client), 1.0);

    at("graph_withdraw", &mut client, "there", 0).unwrap();
    assert_eq!(blamed(&mut client), Value::Null);
    at("graph_restore", &mut client, "there", 0).unwrap();
    assert_eq!(blamed(&mut client), 1.0);

    // A result can be corrected too, and has no observation to bring back.
    let set = json!({"graph": "case", "name": "blamed", "tick": 0, "value": 0});
    client.call("graph_correct", set).unwrap();
    at("graph_restore", &mut client, "blamed", 0).unwrap();
    assert_eq!(blamed(&mut client), 1.0);

    let reason = at("graph_withdraw", &mut client, "alibi", 0).unwrap_err();
    assert_eq!(reason, "nothing was observed for alibi at tick 0");
}
