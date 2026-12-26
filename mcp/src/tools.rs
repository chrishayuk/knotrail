//! What a model can do with a graph.
use crate::{
    graphs::Graphs,
    plan::{numbered, Names, Operation},
};
use knotrail_cli::{live::Live, Result};
use serde::{de::DeserializeOwned, Deserialize};
use serde_json::{json, Map, Value};
use std::collections::BTreeMap;

pub const ALL: [Tool; 9] = [
    Tool::Create,
    Tool::Observe,
    Tool::Status,
    Tool::Explain,
    Tool::Correct,
    Tool::Withdraw,
    Tool::Try,
    Tool::Revise,
    Tool::Check,
];
#[derive(Clone, Copy, PartialEq)]
pub enum Tool {
    Create,
    Observe,
    Status,
    Explain,
    Correct,
    Withdraw,
    Try,
    Revise,
    Check,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Planned {
    graph: String,
    operations: Vec<Operation>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Observed {
    graph: String,
    values: BTreeMap<String, f64>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Asked {
    graph: String,
    tick: Option<u64>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Named {
    graph: String,
    name: String,
    tick: Option<u64>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Corrected {
    graph: String,
    name: String,
    tick: u64,
    value: f64,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Withdrawn {
    graph: String,
    name: String,
    tick: u64,
}
fn given<T: DeserializeOwned>(arguments: Value) -> Result<T> {
    serde_json::from_value(arguments).map_err(|e| format!("arguments: {e}"))
}
impl Tool {
    pub fn named(name: &str) -> Option<Self> {
        ALL.into_iter().find(|tool| tool.name() == name)
    }
    const fn name(self) -> &'static str {
        match self {
            Self::Create => "graph_create",
            Self::Observe => "graph_observe",
            Self::Status => "graph_status",
            Self::Explain => "graph_explain",
            Self::Correct => "graph_correct",
            Self::Withdraw => "graph_withdraw",
            Self::Try => "graph_try",
            Self::Revise => "graph_revise",
            Self::Check => "graph_check",
        }
    }
    const fn description(self) -> &'static str {
        match self {
            Self::Create => {
                "Create a graph of named inputs and calculations. It stays on disk until \
                 somebody deletes its directory. Fails if the name is taken."
            }
            Self::Observe => {
                "Record what was learned as one new tick and work out what follows. Inputs \
                 left out keep their last value. Ticks count from zero."
            }
            Self::Status => {
                "Show every value at a tick, by default the last one, or what it waits for."
            }
            Self::Explain => {
                "Show one result with everything it rests on, down to the inputs, or where \
                 its waiting starts."
            }
            Self::Correct => {
                "Replace what was recorded for an input at an earlier tick, or any result, \
                 and work out again what depends on it."
            }
            Self::Withdraw => {
                "Let an earlier observation no longer count. What depends on it goes back \
                 to the value before, or waits."
            }
            Self::Try => {
                "Run other operations on everything observed so far and report what would \
                 change. Saves nothing."
            }
            Self::Revise => {
                "Replace the operations and work everything out again from what was \
                 observed. Operations are recognised by name. Try it first."
            }
            Self::Check => "Compare every result with a calculation from nothing.",
        }
    }
    pub fn declaration(self) -> Value {
        json!({
            "name": self.name(),
            "description": self.description(),
            "inputSchema": self.schema(),
            "annotations": {
                "readOnlyHint": matches!(
                    self,
                    Self::Status | Self::Explain | Self::Try | Self::Check
                ),
                "openWorldHint": false,
            },
        })
    }
    fn schema(self) -> Value {
        let text = |about: &str| json!({"type": "string", "description": about});
        let tick = json!({"type": "integer", "minimum": 0, "description": "Which tick"});
        let mut fields = Map::new();
        let mut optional = None;
        fields.insert("graph".into(), text("Name of the graph"));
        match self {
            Self::Create | Self::Try | Self::Revise => {
                fields.insert("operations".into(), operations());
            }
            Self::Observe => {
                let about = "A number for each input, by name. Use 1 and 0 for yes and no";
                let number = json!({"type": "number"});
                let values = json!({
                    "type": "object", "description": about, "additionalProperties": number,
                });
                fields.insert("values".into(), values);
            }
            Self::Status => {
                fields.insert("tick".into(), tick);
                optional = Some("tick");
            }
            Self::Explain => {
                fields.insert("name".into(), text("Name of the operation"));
                fields.insert("tick".into(), tick);
                optional = Some("tick");
            }
            Self::Correct => {
                fields.insert("name".into(), text("Name of the operation"));
                fields.insert("tick".into(), tick);
                fields.insert("value".into(), json!({"type": "number"}));
            }
            Self::Withdraw => {
                fields.insert("name".into(), text("Name of the input"));
                fields.insert("tick".into(), tick);
            }
            Self::Check => {}
        }
        let required = fields.keys().filter(|f| Some(f.as_str()) != optional);
        let required: Vec<_> = required.collect();
        json!({
            "type": "object",
            "required": required,
            "properties": fields,
            "additionalProperties": false,
        })
    }
    pub fn run(self, graphs: &Graphs, arguments: Value) -> Result<Value> {
        match self {
            Self::Create => {
                let Planned { graph, operations } = given(arguments)?;
                let live = Live::start(&graphs.path(&graph)?, &numbered(&operations))?;
                named(live.status(None)?)
            }
            Self::Observe => {
                let Observed { graph, values } = given(arguments)?;
                let values: Vec<_> = values.iter().map(|(n, v)| format!("{n}={v}")).collect();
                let values: Vec<_> = values.iter().map(String::as_str).collect();
                named(graphs.open(&graph)?.observe(&values)?)
            }
            Self::Status => {
                let Asked { graph, tick } = given(arguments)?;
                named(graphs.open(&graph)?.status(tick)?)
            }
            Self::Explain => {
                let Named { graph, name, tick } = given(arguments)?;
                explain(&named(graphs.open(&graph)?.status(tick)?)?, &name)
            }
            Self::Correct => {
                let Corrected {
                    graph,
                    name,
                    tick,
                    value,
                } = given(arguments)?;
                let value = value.to_string();
                named(graphs.open(&graph)?.correct(tick, &name, Some(&value))?)
            }
            Self::Withdraw => {
                let Withdrawn { graph, name, tick } = given(arguments)?;
                named(graphs.open(&graph)?.withdraw(tick, &name)?)
            }
            Self::Try | Self::Revise => {
                let Planned { graph, operations } = given(arguments)?;
                let live = graphs.open(&graph)?;
                let mut names = Names::of(&live.status(None)?);
                names.learn(&operations);
                let plan = numbered(&operations);
                let report = match self {
                    Self::Try => live.compare(&plan)?,
                    _ => {
                        let mut live = live;
                        live.revise(&graphs.path(&graph)?, &plan)?
                    }
                };
                Ok(names.put(report))
            }
            Self::Check => {
                let Asked { graph, .. } = given(arguments)?;
                let mut live = graphs.open(&graph)?;
                let names = Names::of(&live.status(None)?);
                Ok(names.put(live.check()?))
            }
        }
    }
}
fn named(status: Value) -> Result<Value> {
    Ok(Names::of(&status).put(status))
}
/// One result and all it rests on, each once, nearest first.
fn explain(status: &Value, name: &str) -> Result<Value> {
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
fn operations() -> Value {
    let named = json!({"type": "string"});
    json!({
        "type": "array",
        "minItems": 1,
        "description": "Inputs and calculations. The order does not matter, and none \
                        may depend on itself",
        "items": {
            "type": "object",
            "required": ["name", "does"],
            "additionalProperties": false,
            "properties": {
                "name": {"type": "string", "description": "Unique, with a letter and no ="},
                "does": {
                    "description": "input: the last value observed. sum and product: of \
                                    each value read times its weight. at_least: 1 once \
                                    that many of the values read are not zero, 0 once \
                                    that is impossible. fingerprint: changes when the \
                                    history behind the values does, even if they do not",
                    "oneOf": [
                        {"enum": ["input", "sum", "product", "fingerprint"]},
                        {
                            "type": "object",
                            "required": ["at_least"],
                            "additionalProperties": false,
                            "properties": {"at_least": {
                                "type": "object",
                                "required": ["needed"],
                                "additionalProperties": false,
                                "properties": {"needed": {"type": "integer", "minimum": 1}},
                            }},
                        },
                    ],
                },
                "reads": {
                    "type": "array",
                    "description": "Names to read. A weight is 1 unless given",
                    "items": {"oneOf": [named, {
                        "type": "object",
                        "required": ["name", "weight"],
                        "additionalProperties": false,
                        "properties": {"name": named, "weight": {"type": "number"}},
                    }]},
                },
            },
        },
    })
}
