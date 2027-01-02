//! Graphs that compute, wait and change, driven one command at a time.
//!
//! Experimental, like the engine feature underneath. Stored bytes will change.
mod change;
mod comparison;
mod formula;
mod plan;
mod reach;
mod store;
mod view;

use crate::{checked, read, Result};
pub use change::Change;
pub(crate) use formula::Bits;
use knotrail::{compute::Refusal, Error};
use serde_json::Value;
use std::path::Path;
pub use store::Live;

const DEMO: &[u8] = include_bytes!("../../plans/shop.json");
/// Leads a bound on the operations that a change may take.
const MOST: &str = "--most";
/// In place of a value, takes a correction back.
const ORIGINAL: &str = "original";

/// Why the engine refused, as a sentence. Its debug form names types of the
/// library, which says little to whoever typed the command.
fn told<T>(done: std::result::Result<T, Refusal<String>>) -> Result<T> {
    done.map_err(|refusal| match refusal {
        Refusal::Graph(reason) => unusable(reason),
        Refusal::Budget(..) => format!("{refusal}, so nothing was changed. Allow more with {MOST}"),
        other => other.to_string(),
    })
}
fn unusable(reason: Error) -> String {
    format!("the graph cannot be used: {reason}")
}

pub const HELP: &str = r#"Experimental: a graph that computes, waits for what is missing and edits itself

  knotrail live demo DIR
  knotrail live start DIR PLAN.json
  knotrail live try DIR PLAN.json
  knotrail live revise DIR PLAN.json
  knotrail live check DIR
  knotrail live observe DIR [NAME=VALUE ...]
  knotrail live status DIR [TICK]
  knotrail live reach DIR NAME
  knotrail live why DIR NAME INPUT
  knotrail live correct DIR TICK NAME VALUE|original
  knotrail live withdraw DIR TICK NAME
  knotrail live reinstate DIR TICK NAME

try reports what revise would change and saves nothing. reach lists all that an
operation depends on and all that depends on it. why shows the shortest way by which
it depends on another one.

Put --most N before try, revise, observe, correct, withdraw or reinstate to refuse a
change that would take more than N operations, everything it wakes included.

DIR must be new for demo and start. Each observe runs one tick. Ticks start at
zero. A name can also be an ID. See docs/cli.md."#;

pub fn run(args: &[&str]) -> Result<Value> {
    let number = |text: &str| checked(text.parse::<u64>());
    match args {
        [MOST, most, rest @ ..] => change(rest, number(most)?),
        ["demo", dir] => Live::start(Path::new(dir), DEMO)?.status(None),
        ["start", dir, plan] => Live::start(Path::new(dir), &read(plan)?)?.status(None),
        ["status", dir] => Live::resume(Path::new(dir))?.status(None),
        ["status", dir, at] => Live::resume(Path::new(dir))?.status(Some(number(at)?)),
        ["reach", dir, node] => Live::resume(Path::new(dir))?.view().reach(node),
        ["why", dir, node, input] => Live::resume(Path::new(dir))?.view().why(node, input),
        _ => change(args, u64::MAX),
    }
}
fn change(args: &[&str], most: u64) -> Result<Value> {
    let tick = |text: &str| checked(text.parse::<u64>());
    let resume = |dir: &str| -> Result<Live> {
        let mut live = Live::resume(Path::new(dir))?;
        live.allow(most);
        Ok(live)
    };
    match args {
        ["try", dir, plan] => resume(dir)?.compare(&read(plan)?),
        ["revise", dir, plan] => resume(dir)?.revise(&read(plan)?),
        ["check", dir] => resume(dir)?.check(),
        ["observe", dir, values @ ..] => resume(dir)?.change(&Change::observed(values)?),
        ["correct", dir, at, node, value] => {
            let at = tick(at)?;
            resume(dir)?.change(&match *value {
                ORIGINAL => Change::Uncorrect(at, node),
                value => Change::Correct(at, node, change::number(value)?),
            })
        }
        ["withdraw", dir, at, node] => resume(dir)?.change(&Change::Withdraw(tick(at)?, node)),
        ["reinstate", dir, at, node] => resume(dir)?.change(&Change::Reinstate(tick(at)?, node)),
        _ => Err(HELP.into()),
    }
}
