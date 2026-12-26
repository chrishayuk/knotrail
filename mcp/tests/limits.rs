//! What a model cannot do to the server, however it asks.
mod client;
use client::{Client, Scratch};
use serde_json::{json, Value};
use std::fs;

fn inputs(count: usize) -> Value {
    (0..count)
        .map(|at| json!({"name": format!("in{at}"), "does": "input"}))
        .collect()
}
fn create(client: &mut Client, graph: &str, operations: Value) -> Result<Value, String> {
    client.call(
        "graph_create",
        json!({"graph": graph, "operations": operations}),
    )
}
#[test]
fn a_graph_takes_ticks_only_while_a_call_can_still_read_it() {
    // As many operations as a plan can have, so that few ticks are enough.
    const OPERATIONS: usize = 4096;
    const TICKS: u64 = (1 << 15) / OPERATIONS as u64;
    let root = Scratch::new();
    let mut client = Client::new(&root);
    create(&mut client, "wide", inputs(OPERATIONS)).unwrap();
    let observe = |client: &mut Client| {
        client.call(
            "graph_observe",
            json!({"graph": "wide", "values": {"in0": 1}}),
        )
    };
    for tick in 0..TICKS {
        assert_eq!(observe(&mut client).unwrap()["ticks"], tick + 1);
    }
    let refused = observe(&mut client).unwrap_err();
    assert!(refused.contains("nothing was recorded"), "{refused}");
    let status = client
        .call("graph_status", json!({"graph": "wide"}))
        .unwrap();
    assert_eq!(status["ticks"], TICKS);
    // What is there can still be changed.
    let corrected = json!({"graph": "wide", "name": "in0", "tick": 0, "value": 2});
    client.call("graph_correct", corrected).unwrap();
    client.close();
}
#[test]
fn the_directory_takes_only_so_many_graphs() {
    const MOST: usize = 256;
    let root = Scratch::new();
    // Whatever is there counts, because it takes room as well.
    for at in 1..MOST {
        fs::create_dir(root.0.join(format!("other{at}"))).unwrap();
    }
    let mut client = Client::new(&root);
    create(&mut client, "last", inputs(1)).unwrap();
    let refused = create(&mut client, "more", inputs(1)).unwrap_err();
    assert!(refused.contains("at most 256"), "{refused}");
    assert!(!root.0.join("more").exists());
    // Only graphs are named as known, and not all of many.
    let unknown = client.call("graph_status", json!({"graph": "nowhere"}));
    assert!(unknown.unwrap_err().ends_with("Known: last"));
    client.close();
}
#[test]
fn a_message_that_is_too_long_is_answered_and_the_next_one_too() {
    const MOST: usize = 4 << 20;
    let root = Scratch::new();
    let mut client = Client::new(&root);
    for extra in [1, MOST] {
        let long = "a".repeat(MOST + extra);
        client.send(&format!(
            r#"{{"jsonrpc":"2.0","id":1,"method":"ping","params":"{long}"}}"#
        ));
        let answer = client.receive();
        assert_eq!(
            (&answer["id"], &answer["error"]["code"]),
            (&json!(null), &json!(-32600))
        );
    }
    let found = client.ask("server/discover", json!({}));
    assert!(found["result"]["supportedVersions"].is_array());
    client.close();
}
#[test]
fn an_answer_is_not_answered() {
    let root = Scratch::new();
    let mut client = Client::new(&root);
    client.send(r#"{"jsonrpc":"2.0","id":5,"result":{}}"#);
    client.send(r#"{"jsonrpc":"2.0","id":6,"error":{"code":1,"message":"no"}}"#);
    // The next answer belongs to this request, which checks its own id.
    let found = client.ask("server/discover", json!({}));
    assert!(found["result"]["supportedVersions"].is_array());
    client.close();
}
#[test]
fn a_tool_takes_nothing_that_it_does_not_declare() {
    let root = Scratch::new();
    let mut client = Client::new(&root);
    let list = client.ask("tools/list", json!({}));
    for tool in list["result"]["tools"].as_array().unwrap() {
        let name = tool["name"].as_str().unwrap();
        let refused = client.call(name, json!({"graph": "g", "undeclared": 1}));
        let refused = refused.unwrap_err();
        assert!(refused.contains("unknown field"), "{name}: {refused}");
    }
    let mut read = |does: &str, read: Value| {
        let operations = json!([
            {"name": "a", "does": "input"},
            {"name": "b", "does": does, "reads": [read]}
        ]);
        create(&mut client, "g", operations)
    };
    let refused = read("sum", json!({"name": "a", "weight": 2, "undeclared": 1}));
    assert!(refused.is_err());
    // A weight that would be ignored is not taken either.
    for does in ["and", "or", "none", "fingerprint"] {
        let refused = read(does, json!({"name": "a", "weight": 0})).unwrap_err();
        assert!(
            refused.contains("only sum and product take a weight"),
            "{refused}"
        );
    }
    assert_eq!(fs::read_dir(&root.0).unwrap().count(), 0);
    read("sum", json!({"name": "a", "weight": 2})).unwrap();
    client.close();
}
