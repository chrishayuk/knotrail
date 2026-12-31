//! LEARN-INVOKE-001. The training graph fits the choice and the ordered binding.
//! Inference reads only frozen decisions and never receives evaluation labels.
#[path = "../execution.rs"]
mod execution;
#[path = "invoke/predict.rs"]
mod predict;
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
const PROTOCOL: &str = "LEARN-INVOKE-001/1";
const BRANCH: &str = "invoke";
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
#[derive(Deserialize)]
#[serde(untagged)]
enum Query {
    One(i64, String, i64),
    Two(i64, String, i64, String, i64),
}
#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "lowercase", deny_unknown_fields)]
enum Request {
    Fit {
        observations: Vec<Observation>,
        #[serde(default)]
        fixed_order: bool,
    },
    Read {
        pin: String,
    },
    Append {
        pin: String,
        observations: Vec<Observation>,
    },
    Predict {
        pin: String,
        queries: Vec<Query>,
    },
}

fn process(path: &Path, request: Request) -> Result<Json> {
    let (mut repo, parent, observations, fixed) = match request {
        Request::Fit {
            observations,
            fixed_order,
        } => {
            if path.exists() {
                return Err("repository already exists".into());
            }
            (None, None, observations, fixed_order)
        }
        _ => {
            let file = Repository::open(path, Durability::Device)?;
            let store = file.load(Verify::Now)?;
            match request {
                Request::Read { pin } => return train::inspect(&reopen(&store, &pin)?),
                Request::Predict { pin, queries } => {
                    return predict::run(&reopen(&store, &pin)?, queries)
                }
                Request::Append { pin, observations } => {
                    let graph = reopen(&store, &pin)?;
                    if file.head(BRANCH)? != Some(graph.commit()) {
                        return Err("stale parent".into());
                    }
                    (
                        Some(file),
                        Some(graph.commit()),
                        observations,
                        train::fixed(&graph)?,
                    )
                }
                _ => unreachable!(),
            }
        }
    };
    if observations.is_empty() {
        return Err("empty training set".into());
    }
    let load = || -> Result<Store<'static>> {
        Ok(match &repo {
            Some(r) => r.load(Verify::Now)?,
            None => Store::new(),
        })
    };
    // Stage and execute the whole proposed graph before recording the choices.
    let mut trial = load()?;
    let prior = parent.map(|p| Graph::open(&trial, p)).transpose()?;
    let mut edits = train::extend(prior.as_ref(), &observations, fixed)?;
    let provisional = commit(&trial, parent.as_slice(), &edits)?.admit(&mut trial)?;
    train::freeze(&Graph::open(&trial, provisional)?, &mut edits)?;
    let mut store = load()?;
    let complete = commit(&store, parent.as_slice(), &edits)?;
    let pin = complete.clone().admit(&mut store)?;
    let receipt = train::inspect(&reopen(&store, &hex(pin))?)?;
    let mut file = match repo.take() {
        Some(file) => file,
        None => Repository::create(path, Durability::Device)?,
    };
    file.publish(BRANCH, &complete, &[])?;
    Ok(receipt)
}

fn main() -> Result<()> {
    let path = std::env::args_os()
        .nth(1)
        .ok_or("usage: learn-invoke PATH")?;
    for line in io::stdin().lock().lines() {
        let response = serde_json::from_str(&line?)
            .map_err(Into::into)
            .and_then(|r| process(Path::new(&path), r));
        println!(
            "{}",
            response.unwrap_or_else(|e| json!({"ok":false,"error":e.to_string()}))
        );
    }
    Ok(())
}
