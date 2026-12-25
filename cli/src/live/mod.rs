//! Graphs that compute, wait and change, driven one command at a time.
//!
//! Experimental, like the engine feature underneath. Stored bytes will change.
mod formula;
mod plan;
mod store;

use crate::{checked, read, Result};
use serde_json::Value;
use std::path::Path;
use store::Live;

const DEMO: &[u8] = include_bytes!("../../plans/shop.json");
/// In place of a value, takes a correction back.
const ORIGINAL: &str = "original";

pub const HELP: &str = r#"Experimental: a graph that computes, waits for what is missing and edits itself

  knotrail live demo DIR
  knotrail live start DIR PLAN.json
  knotrail live observe DIR [NAME=VALUE ...]
  knotrail live status DIR [TICK]
  knotrail live correct DIR TICK NAME VALUE|original
  knotrail live withdraw DIR TICK NAME
  knotrail live reinstate DIR TICK NAME

DIR must be new for demo and start. Each observe runs one tick. Ticks start at
zero. A name can also be an ID. See docs/cli.md."#;

pub fn run(args: &[&str]) -> Result<Value> {
    let tick = |text: &str| checked(text.parse::<u64>());
    let resume = |dir: &str| Live::resume(Path::new(dir));
    match args {
        ["demo", dir] => Live::start(Path::new(dir), DEMO)?.status(None),
        ["start", dir, plan] => Live::start(Path::new(dir), &read(plan)?)?.status(None),
        ["observe", dir, values @ ..] => resume(dir)?.observe(values),
        ["status", dir] => resume(dir)?.status(None),
        ["status", dir, at] => resume(dir)?.status(Some(tick(at)?)),
        ["correct", dir, at, node, value] => {
            let value = (*value != ORIGINAL).then_some(*value);
            resume(dir)?.correct(tick(at)?, node, value)
        }
        ["withdraw", dir, at, node] => resume(dir)?.withdraw(tick(at)?, node),
        ["reinstate", dir, at, node] => resume(dir)?.reinstate(tick(at)?, node),
        _ => Err(HELP.into()),
    }
}
