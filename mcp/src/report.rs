//! What a model is told about a graph. Short, because it reads all of it, and
//! names instead of numbers.
use crate::plan::Names;
use knotrail_cli::Result;
use serde_json::{json, Map, Value};
use std::collections::BTreeMap;

/// Every value, and for the rest the inputs that are missing. After a change
/// also which operations ran.
pub fn brief(status: Value) -> Value {
    let status = named(status);
    let (mut values, mut waiting) = (Map::new(), Map::new());
    for operation in status["operations"].as_array().into_iter().flatten() {
        let Some(name) = operation["name"].as_str() else {
            continue;
        };
        if let Some(value) = operation.get("value") {
            values.insert(name.into(), value.clone());
        } else if let Some(waits) = operation.get("waits_for") {
            waiting.insert(name.into(), names(waits));
        }
    }
    let mut brief = json!({
        "tick": status["tick"],
        "ticks": status["ticks"],
        "values": values,
        "waiting_for": waiting,
    });
    if let Some(ran) = status.get("ran") {
        brief["ran"] = names(ran);
    }
    brief
}
pub fn named(status: Value) -> Value {
    Names::of(&status).put(status)
}
/// Each name once, in order.
fn names(entries: &Value) -> Value {
    let entries = entries.as_array().into_iter().flatten();
    let names: std::collections::BTreeSet<_> = entries.filter_map(|e| e["name"].as_str()).collect();
    json!(names)
}
/// One result and all it rests on, each once, nearest first.
pub fn explain(status: &Value, name: &str) -> Result<Value> {
    let operations = status["operations"].as_array().ok_or("no operations")?;
    let entries = operations.iter();
    let known: BTreeMap<&str, &Value> = entries
        .filter_map(|o| Some((o["name"].as_str()?, o)))
        .collect();
    let mut order = vec![*known.get_key_value(name).ok_or("no such name")?.0];
    let mut at = 0;
    while let Some(next) = order.get(at) {
        let reads = known[next]["reads"].as_array().into_iter().flatten();
        for read in reads.filter_map(Value::as_str) {
            if !order.contains(&read) {
                order.push(read);
            }
        }
        at += 1;
    }
    let steps: Vec<_> = order.iter().map(|name| known[name]).collect();
    Ok(json!({"tick": status["tick"], "result": steps[0], "rests_on": steps[1..]}))
}
