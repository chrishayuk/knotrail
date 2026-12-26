//! What a model can do with a graph.
use crate::{
    arguments::{given, Asked, Corrected, Named, Observed, Placed, Planned, Supposed},
    graphs::{self, Graphs},
    plan::{numbered, Names},
    schema,
};
use knotrail_cli::{
    live::{Change, Live},
    Result,
};
use serde_json::{json, Value};
use std::collections::BTreeMap;

pub const ALL: [Tool; 11] = [
    Tool::Create,
    Tool::Observe,
    Tool::Status,
    Tool::Explain,
    Tool::Correct,
    Tool::Withdraw,
    Tool::Restore,
    Tool::Suppose,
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
    Restore,
    Suppose,
    Try,
    Revise,
    Check,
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
            Self::Restore => "graph_restore",
            Self::Suppose => "graph_suppose",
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
            Self::Restore => {
                "Take back a correction or a withdrawal, so that the original observation \
                 counts again."
            }
            Self::Suppose => {
                "What if: make changes to the evidence, report which results would differ \
                 at the last tick, and take everything back. Saves nothing."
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
                    Self::Status | Self::Explain | Self::Suppose | Self::Try | Self::Check
                ),
                "openWorldHint": false,
            },
        })
    }
    fn schema(self) -> Value {
        let (mut fields, optional): (Value, &[&str]) = match self {
            Self::Create | Self::Try | Self::Revise => {
                (json!({"operations": schema::operations()}), &[])
            }
            Self::Observe => (json!({"values": schema::values()}), &[]),
            Self::Status => (json!({"tick": schema::tick()}), &["tick"]),
            Self::Explain => {
                let name = schema::text("Name of the operation");
                (json!({"name": name, "tick": schema::tick()}), &["tick"])
            }
            Self::Correct => {
                let name = schema::text("Name of the operation");
                let value = schema::number();
                (
                    json!({"name": name, "tick": schema::tick(), "value": value}),
                    &[],
                )
            }
            Self::Withdraw | Self::Restore => {
                let name = schema::text("Name of the input");
                (json!({"name": name, "tick": schema::tick()}), &[])
            }
            Self::Suppose => (json!({"changes": schema::changes()}), &[]),
            Self::Check => (json!({}), &[]),
        };
        fields["graph"] = schema::text("Name of the graph");
        schema::object(fields, optional)
    }
    pub fn run(self, graphs: &Graphs, arguments: Value) -> Result<Value> {
        match self {
            Self::Create => {
                let Planned { graph, operations } = given(arguments)?;
                let live = Live::start(&graphs.path(&graph)?, &numbered(&operations))?;
                named(live.status(None)?)
            }
            Self::Observe => {
                let news: Observed = given(arguments)?;
                named(graphs.open(&news.graph)?.change(&news.change())?)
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
                let news: Corrected = given(arguments)?;
                named(graphs.open(&news.graph)?.change(&news.change())?)
            }
            Self::Withdraw => {
                let Placed { graph, name, tick } = given(arguments)?;
                named(
                    graphs
                        .open(&graph)?
                        .change(&Change::Withdraw(tick, &name))?,
                )
            }
            Self::Restore => {
                let Placed { graph, name, tick } = given(arguments)?;
                named(graphs.open(&graph)?.change(&Change::Restore(tick, &name))?)
            }
            Self::Suppose => {
                let news: Supposed = given(arguments)?;
                let changes = news.changes()?;
                let mut live = graphs.open(&news.graph)?;
                // All of them together may take as much as any other call.
                live.allow(graphs::MOST / changes.len() as u64);
                let names = Names::of(&live.status(None)?);
                Ok(names.put(live.suppose(&changes)?))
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
