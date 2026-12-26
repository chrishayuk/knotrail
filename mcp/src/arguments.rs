//! What a model says when it calls a tool. None of it is trusted.
use crate::plan::Operation;
use knotrail_cli::{live::Change, Result};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

/// Most changes that one what-if can hold.
pub const MOST_CHANGES: usize = 64;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Planned {
    pub graph: String,
    pub operations: Vec<Operation>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Observed {
    pub graph: String,
    values: BTreeMap<String, f64>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Asked {
    pub graph: String,
    pub tick: Option<u64>,
}
/// A graph and nothing else.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Only {
    pub graph: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Named {
    pub graph: String,
    pub name: String,
    pub tick: Option<u64>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Corrected {
    pub graph: String,
    name: String,
    tick: u64,
    value: f64,
}
/// An operation at a tick, for good or bad.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Placed {
    pub graph: String,
    pub name: String,
    pub tick: u64,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Supposed {
    pub graph: String,
    changes: Vec<News>,
}
/// One change, flat, because clients often leave nested schemas out of what the
/// model sees.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct News {
    does: Kind,
    name: String,
    value: Option<f64>,
    tick: Option<u64>,
}
#[derive(Clone, Copy, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Observe,
    Correct,
    Withdraw,
    Restore,
}
impl Kind {
    pub const ALL: [Self; 4] = [Self::Observe, Self::Correct, Self::Withdraw, Self::Restore];
}
impl Observed {
    pub fn change(&self) -> Change<'_> {
        Change::Observe(self.values.iter().map(|(n, v)| (n.as_str(), *v)).collect())
    }
}
impl Corrected {
    pub fn change(&self) -> Change<'_> {
        Change::Correct(self.tick, &self.name, self.value)
    }
}
impl Supposed {
    pub fn changes(&self) -> Result<Vec<Change<'_>>> {
        if !(1..=MOST_CHANGES).contains(&self.changes.len()) {
            return Err(format!("expected 1 to {MOST_CHANGES} changes"));
        }
        self.changes.iter().map(News::change).collect()
    }
}
impl News {
    fn change(&self) -> Result<Change<'_>> {
        let name = self.name.as_str();
        Ok(match (self.does, self.value, self.tick) {
            (Kind::Observe, Some(value), None) => Change::Observe(vec![(name, value)]),
            (Kind::Correct, Some(value), Some(tick)) => Change::Correct(tick, name, value),
            (Kind::Withdraw, None, Some(tick)) => Change::Withdraw(tick, name),
            (Kind::Restore, None, Some(tick)) => Change::Restore(tick, name),
            _ => {
                return Err(format!(
                    "{name}: observe takes a value, correct a value and a tick, \
                     withdraw and restore a tick"
                ))
            }
        })
    }
}
pub fn given<T: DeserializeOwned>(arguments: Value) -> Result<T> {
    serde_json::from_value(arguments).map_err(|e| format!("arguments: {e}"))
}
