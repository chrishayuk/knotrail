//! The server as a client sees it: a process that reads and writes lines.
mod client;
use client::{names, Client, Scratch, LATEST, VERSION};
use serde_json::{json, Value};
use std::fs;

const WRONG_VERSION: i64 = -32022;

/// A trip costs what the tickets and the hotel cost, and needs two agreements.
fn trip() -> Value {
    json!([
        {"name": "ticket", "does": "input"},
        {"name": "hotel", "does": "input"},
        {"name": "ada", "does": "input"},
        {"name": "ben", "does": "input"},
        {"name": "cleo", "does": "input"},
        {"name": "cost", "does": "sum", "reads": [{"name": "ticket", "weight": 3}, "hotel"]},
        {"name": "agreed", "does": "at_least", "needed": 2, "reads": ["ada", "ben", "cleo"]},
        {"name": "booking", "does": "product", "reads": ["cost", "agreed"]}
    ])
}
#[test]
fn a_correction_halfway_redoes_only_what_depends_on_it() {
    let root = Scratch::new();
    let mut client = Client::new(&root);
    let call = |client: &mut Client, tool, values| client.call(tool, values).unwrap();
    call(
        &mut client,
        "graph_create",
        json!({"graph": "trip", "operations": trip()}),
    );
    let values = json!({"ticket": 100, "hotel": 250, "ada": 1});
    let status = call(
        &mut client,
        "graph_observe",
        json!({"graph": "trip", "values": values}),
    );
    assert_eq!(status["values"]["cost"], 550.0);
    assert_eq!(status["waiting_for"]["booking"], json!(["ben", "cleo"]));

    // Another process goes on from what is on disk.
    client.close();
    let mut client = Client::new(&root);
    let values = json!({"graph": "trip", "values": {"ben": 1}});
    let status = call(&mut client, "graph_observe", values);
    assert_eq!(status["values"]["booking"], 550.0);

    // The hotel was wrong from the start. Nobody has to agree again.
    let wrong = json!({"graph": "trip", "name": "hotel", "tick": 0, "value": 300});
    let status = call(&mut client, "graph_correct", wrong);
    assert_eq!(status["values"]["booking"], 600.0);
    let ran = status["ran"].as_array().unwrap();
    assert!(
        ran.contains(&json!("booking")) && !ran.contains(&json!("agreed")),
        "{ran:?}"
    );

    let why = json!({"graph": "trip", "name": "booking"});
    let why = call(&mut client, "graph_explain", why);
    assert_eq!(why["result"]["value"], 600.0);
    let rests_on = ["ada", "agreed", "ben", "cleo", "cost", "hotel", "ticket"];
    assert_eq!(names(&why["rests_on"]), rests_on);

    let gone = json!({"graph": "trip", "name": "ada", "tick": 0});
    let status = call(&mut client, "graph_withdraw", gone);
    assert_eq!(status["waiting_for"]["booking"], json!(["ada", "cleo"]));
    let check = call(&mut client, "graph_check", json!({"graph": "trip"}));
    assert_eq!(check["mismatches"], json!([]));
    client.close();
}
#[test]
fn another_plan_is_tried_without_a_trace_and_then_followed() {
    let root = Scratch::new();
    let mut client = Client::new(&root);
    let plan = |weight: u64| {
        json!({"graph": "g", "operations": [
            {"name": "a", "does": "input"},
            {"name": "twice", "does": "sum", "reads": [{"name": "a", "weight": weight}]},
            {"name": "end", "does": "sum", "reads": ["twice"]}
        ]})
    };
    client.call("graph_create", plan(2)).unwrap();
    let values = json!({"graph": "g", "values": {"a": 5}});
    client.call("graph_observe", values).unwrap();
    let tried = client.call("graph_try", plan(3)).unwrap();
    assert_eq!(names(&tried["replaced"]), ["twice"]);
    assert_eq!(names(&tried["noticed"]), ["end"]);
    let status = client.call("graph_status", json!({"graph": "g"})).unwrap();
    assert_eq!(status["values"]["end"], 10.0);
    let status = client.call("graph_revise", plan(3)).unwrap();
    assert_eq!(status["values"]["end"], 15.0);
}
#[test]
fn and_and_or_are_decided_as_early_as_possible() {
    let root = Scratch::new();
    let mut client = Client::new(&root);
    let plan = json!({"graph": "g", "operations": [
        {"name": "a", "does": "input"},
        {"name": "b", "does": "input"},
        {"name": "both", "does": "and", "reads": ["a", "b"]},
        {"name": "either", "does": "or", "reads": ["a", "b"]}
    ]});
    client.call("graph_create", plan).unwrap();
    for (values, both, either) in [
        (json!({"a": 1}), json!(null), json!(1.0)),
        (json!({"a": 0}), json!(0.0), json!(null)),
        (json!({"a": 1, "b": 1}), json!(1.0), json!(1.0)),
        (json!({"a": 0, "b": 0}), json!(0.0), json!(0.0)),
    ] {
        let news = json!({"graph": "g", "values": values});
        let status = client.call("graph_observe", news).unwrap();
        assert_eq!(status["values"]["both"], both);
        assert_eq!(status["values"]["either"], either);
    }
    for does in ["and", "or"] {
        let plan = json!({"graph": "h", "operations": [{"name": "a", "does": does}]});
        let reason = client.call("graph_create", plan).unwrap_err();
        assert_eq!(reason, "a: and, or read something");
    }
}
#[test]
fn names_cannot_lead_out_of_the_directory() {
    let root = Scratch::new();
    let other = Scratch::new();
    let mut client = Client::new(&root);
    let plan = |graph: &str| json!({"graph": graph, "operations": trip()});
    let long = "a".repeat(65);
    for name in [
        "", ".", "..", "../x", "/tmp/x", "a/b", "A", "a b", "a\n", "a\0", &long,
    ] {
        client.call("graph_create", plan(name)).unwrap_err();
        client
            .call("graph_status", json!({ "graph": name }))
            .unwrap_err();
    }
    assert_eq!(fs::read_dir(&root.0).unwrap().count(), 0);
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(&other.0, root.0.join("link")).unwrap();
        let reason = client.call("graph_status", json!({"graph": "link"}));
        assert!(reason.unwrap_err().contains("there is no graph"));
        client.call("graph_create", plan("link")).unwrap_err();
        assert_eq!(fs::read_dir(&other.0).unwrap().count(), 0);
    }
}
#[test]
fn what_a_tool_refuses_changes_nothing_and_says_why() {
    let root = Scratch::new();
    let mut client = Client::new(&root);
    let circle = json!([
        {"name": "a", "does": "sum", "reads": ["b"]},
        {"name": "b", "does": "sum", "reads": ["a"]},
        {"name": "after", "does": "sum", "reads": ["a"]}
    ]);
    let reason = client.call("graph_create", json!({"graph": "g", "operations": circle}));
    assert!(reason.unwrap_err().ends_with("a reads b reads a"));
    client
        .call("graph_create", json!({"graph": "g", "operations": trip()}))
        .unwrap();
    for (operation, expected) in [
        (
            json!({"name": "a", "does": "input", "reads": ["b"]}),
            "a: an input reads nothing",
        ),
        (
            json!({"name": "a", "does": "sum", "reads": ["b"]}),
            "a reads b, which is not among",
        ),
    ] {
        let plan = json!({"graph": "h", "operations": [operation]});
        let reason = client.call("graph_create", plan).unwrap_err();
        assert!(reason.contains(expected), "{reason}");
    }
    // Only the operation that counts says how many it needs.
    for (does, needed) in [("at_least", json!(null)), ("sum", json!(1))] {
        let plan = json!([{"name": "a", "does": does, "needed": needed}]);
        let plan = json!({"graph": "h", "operations": plan});
        let reason = client.call("graph_create", plan).unwrap_err();
        assert!(reason.contains("at_least takes needed"), "{reason}");
    }
    let before = client.call("graph_status", json!({"graph": "g"})).unwrap();
    for (tool, arguments) in [
        ("graph_create", json!({"graph": "g", "operations": trip()})),
        (
            "graph_observe",
            json!({"graph": "g", "values": {"cost": 1}}),
        ),
        (
            "graph_observe",
            json!({"graph": "g", "values": {"nobody": 1}}),
        ),
        (
            "graph_observe",
            json!({"graph": "g", "values": {"ada": "yes"}}),
        ),
        ("graph_observe", json!({"graph": "g"})),
        (
            "graph_correct",
            json!({"graph": "g", "name": "ada", "tick": 9, "value": 1}),
        ),
        ("graph_explain", json!({"graph": "g", "name": "nobody"})),
        ("graph_status", json!({"graph": "g", "extra": 1})),
    ] {
        client.call(tool, arguments).unwrap_err();
    }
    let after = client.call("graph_status", json!({"graph": "g"})).unwrap();
    assert_eq!(before, after);
}
#[test]
fn clients_of_both_generations_are_served() {
    let root = Scratch::new();
    let mut client = Client::new(&root);
    // Neither a version nor a handshake.
    let refused = client.raw("tools/list", json!({}));
    assert_eq!(refused["error"]["code"], WRONG_VERSION);
    let old = json!({"_meta": {VERSION: "1900-01-01"}});
    let refused = client.raw("server/discover", old);
    let versions = &refused["error"]["data"]["supported"];
    assert!(versions.as_array().unwrap().contains(&json!(LATEST)));

    let found = &client.ask("server/discover", json!({}))["result"];
    assert_eq!(&found["supportedVersions"], versions);
    let latest = client.ask("tools/list", json!({}));
    assert_eq!(latest["result"]["cacheScope"], "public");

    for (asked, answered) in [("2025-06-18", "2025-06-18"), ("2024-11-05", "2025-11-25")] {
        let opened = client.raw("initialize", json!({"protocolVersion": asked}));
        assert_eq!(opened["result"]["protocolVersion"], answered);
    }
    // A notification gets no answer, so the next one belongs to the ping.
    client.send(r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#);
    assert_eq!(client.raw("ping", json!({}))["result"], json!({}));
    let earlier = client.raw("tools/list", json!({}));
    assert_eq!(earlier["result"]["tools"], latest["result"]["tools"]);
    assert!(earlier["result"].get("resultType").is_none());

    let unknown = client.ask("tools/call", json!({"name": "rm"}));
    assert_eq!(unknown["error"]["code"], -32602);
    assert_eq!(client.ask("nothing", json!({}))["error"]["code"], -32601);
    client.send("{");
    assert_eq!(client.receive()["error"]["code"], -32700);
    client.send("");
    client.send("[]");
    assert_eq!(client.receive()["error"]["code"], -32600);
    client.close();
}
#[test]
fn every_tool_says_exactly_what_it_takes() {
    let root = Scratch::new();
    let mut client = Client::new(&root);
    let list = client.ask("tools/list", json!({}));
    for tool in list["result"]["tools"].as_array().unwrap() {
        let schema = &tool["inputSchema"];
        assert_eq!(schema["additionalProperties"], false);
        for field in schema["required"].as_array().unwrap() {
            assert!(schema["properties"].get(field.as_str().unwrap()).is_some());
        }
        // Each field declared is one that the tool knows.
        for field in schema["properties"].as_object().unwrap().keys() {
            let reason = client.call(tool["name"].as_str().unwrap(), json!({ field: null }));
            assert!(!reason.unwrap_err().contains("unknown field"), "{field}");
        }
    }
}
