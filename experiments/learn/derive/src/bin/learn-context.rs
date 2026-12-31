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
const PROTOCOL: &str = "LEARN-CONTEXT-001/1";
const BRANCH: &str = "context";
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
#[path = "context/search.rs"]
mod scopes;
use std::collections::BTreeMap;
type Attributes = BTreeMap<String, String>;
type Query = (Attributes, Vec<Json>);
type Lesson = (Attributes, Vec<Json>, i64);
const CONFIG: Id = 1 << 44;
const POOL: Id = 2 * CONFIG;
const EXAMPLES: Id = 3 * CONFIG;
const LINKS: Id = 4 * CONFIG;

#[derive(Clone, Copy, Default, PartialEq, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
enum Mode {
    #[default]
    Exhaustive,
    Pooled,
    Fixed,
    Local,
}
impl Mode {
    fn name(self) -> &'static str {
        match self {
            Self::Exhaustive => "exhaustive",
            Self::Pooled => "pooled",
            Self::Fixed => "fixed",
            Self::Local => "local",
        }
    }
    fn read(g: &Graph<'_>) -> Result<Self> {
        let r = g.get(CONFIG)?.record;
        if r.label != "configuration" {
            return Err("missing policy".into());
        }
        match r.get("search") {
            Some(Value::Text("exhaustive")) => Ok(Self::Exhaustive),
            Some(Value::Text("pooled")) => Ok(Self::Pooled),
            Some(Value::Text("fixed")) => Ok(Self::Fixed),
            Some(Value::Text("local")) => Ok(Self::Local),
            _ => Err("unknown search".into()),
        }
    }
}
#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "lowercase", deny_unknown_fields)]
enum Request {
    Fit {
        observations: Vec<Lesson>,
        #[serde(default)]
        search: Mode,
        #[serde(default)]
        keys: Option<Vec<String>>,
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

const NAMES: [&str; 6] = ["key0", "key1", "key2", "key3", "key4", "key5"];
const VALUES: [&str; 6] = ["val0", "val1", "val2", "val3", "val4", "val5"];
fn fields(attrs: &Attributes) -> Vec<(&'static str, Value<'_>)> {
    let mut props = vec![];
    for (i, (k, v)) in attrs.iter().enumerate() {
        props.push((NAMES[i], Value::Text(k)));
        props.push((VALUES[i], Value::Text(v)));
    }
    props
}
fn stored(r: Record<'_>) -> Result<Attributes> {
    let mut a = Attributes::new();
    for (k, v) in NAMES.into_iter().zip(VALUES) {
        match (r.get(k), r.get(v)) {
            (Some(Value::Text(key)), Some(Value::Text(value))) => {
                a.insert(key.into(), value.into());
            }
            (None, None) => break,
            _ => return Err("broken attribute pair".into()),
        }
    }
    Ok(a)
}
impl Request {
    fn configuration(&self) -> Result<Option<Body>> {
        let Self::Fit { search, keys, .. } = self else {
            return Ok(None);
        };
        if keys.is_some() != (*search == Mode::Fixed) {
            return Err("only fixed search takes required keys".into());
        }
        let mut props = vec![("search", Value::Text(search.name()))];
        if let Some(list) = keys {
            if list.len() > NAMES.len()
                || list.iter().collect::<std::collections::BTreeSet<_>>().len() != list.len()
            {
                return Err("invalid fixed keys".into());
            }
            for (i, name) in list.iter().enumerate() {
                props.push((NAMES[i], Value::Text(name)));
                props.push((VALUES[i], Value::Text("")));
            }
        }
        Ok(Some(Body::new("configuration", CONFIG, &props)?))
    }
}

#[path = "structure/driver.rs"]
mod driver;
#[path = "structure/examples.rs"]
mod examples;
fn main() -> Result<()> {
    driver::run()
}
