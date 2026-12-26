//! What a model says when it calls a tool. None of it is trusted.
use crate::plan::Operation;
use knotrail_cli::{live::Change, Result};
use serde::{de::DeserializeOwned, Deserialize};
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
/// The changes that can be supposed, as the tools of the same name take them.
#[derive(Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum News {
    Observe(BTreeMap<String, f64>),
    Correct { name: String, tick: u64, value: f64 },
    Withdraw { name: String, tick: u64 },
    Restore { name: String, tick: u64 },
}
impl Observed {
    pub fn change(&self) -> Change<'_> {
        observed(&self.values)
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
        Ok(self.changes.iter().map(News::change).collect())
    }
}
impl News {
    fn change(&self) -> Change<'_> {
        match self {
            Self::Observe(values) => observed(values),
            Self::Correct { name, tick, value } => Change::Correct(*tick, name, *value),
            Self::Withdraw { name, tick } => Change::Withdraw(*tick, name),
            Self::Restore { name, tick } => Change::Restore(*tick, name),
        }
    }
}
fn observed(values: &BTreeMap<String, f64>) -> Change<'_> {
    Change::Observe(values.iter().map(|(n, v)| (n.as_str(), *v)).collect())
}
pub fn given<T: DeserializeOwned>(arguments: Value) -> Result<T> {
    serde_json::from_value(arguments).map_err(|e| format!("arguments: {e}"))
}
