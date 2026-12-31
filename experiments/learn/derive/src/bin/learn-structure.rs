#[path = "../execution.rs"]
mod execution;
#[path = "invoke/train.rs"]
mod train;

use knotrail::{ordered2::*, Id, Pin};
use knotrail_learn::replay::reopen;
use serde::Deserialize;
use serde_json::{json, Value as Json};
use std::{
    io::{self, BufRead},
    path::Path,
};
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
type Observation = (i64, String, i64, i64);
const PROTOCOL: &str = "LEARN-STRUCTURE-001/1";
const BRANCH: &str = "structure";
const OPS: [&str; 3] = ["add", "sub", "mul"];
fn hex(p: Pin) -> String {
    p.iter().map(|b| format!("{b:02x}")).collect()
}
fn edge(id: Id, target: Id) -> Result<EdgeDecl> {
    Ok(EdgeDecl {
        id,
        target,
        port: 0,
        weight: 1.,
        body: Body::new("read", id, &[])?,
    })
}
#[path = "structure/grammar.rs"]
mod grammar;
#[path = "structure/scopes.rs"]
mod scopes;
use std::collections::BTreeMap;
type Query = (String, Vec<Json>);
type Lesson = (String, Vec<Json>, i64);
const CONFIG: Id = 1 << 44;
const POOL: Id = 2 * CONFIG;
const EXAMPLES: Id = 3 * CONFIG;
const LINKS: Id = 4 * CONFIG;

#[derive(Deserialize, Default, Clone, Copy, PartialEq)]
#[serde(rename_all = "lowercase")]
enum Mode {
    #[default]
    Auto,
    Pooled,
    Separate,
}
impl Mode {
    fn name(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Pooled => "pooled",
            Self::Separate => "separate",
        }
    }
    fn read(graph: &Graph<'_>) -> Result<Self> {
        let r = graph.get(CONFIG)?.record;
        match (r.label, r.get("mode")) {
            ("configuration", Some(Value::Text("auto"))) => Ok(Self::Auto),
            ("configuration", Some(Value::Text("pooled"))) => Ok(Self::Pooled),
            ("configuration", Some(Value::Text("separate"))) => Ok(Self::Separate),
            _ => Err("invalid structure model".into()),
        }
    }
}
#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "lowercase", deny_unknown_fields)]
enum Request {
    Fit {
        observations: Vec<Lesson>,
        #[serde(default)]
        context_mode: Mode,
    },
    Append {
        pin: String,
        observations: Vec<Lesson>,
    },
    Read {
        pin: String,
    },
    Predict {
        pin: String,
        queries: Vec<Query>,
    },
    Withhold {
        pin: String,
        query: Query,
        r#use: Id,
    },
    Restore {
        pin: String,
        from: String,
    },
}

impl Request {
    fn configuration(&self) -> Result<Option<Body>> {
        match self {
            Self::Fit { context_mode, .. } => Ok(Some(Body::new(
                "configuration",
                CONFIG,
                &[("mode", Value::Text(context_mode.name()))],
            )?)),
            _ => Ok(None),
        }
    }
}
fn stored(r: Record<'_>) -> Result<String> {
    match r.get("context") {
        Some(Value::Text(t)) => Ok(t.to_owned()),
        _ => Err("missing context".into()),
    }
}
fn fields(context: &str) -> Vec<(&'static str, Value<'_>)> {
    vec![("context", Value::Text(context))]
}

#[path = "structure/driver.rs"]
mod driver;
#[path = "structure/examples.rs"]
mod examples;
fn main() -> Result<()> {
    driver::run()
}
