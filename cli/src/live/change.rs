//! What can be told to a live graph, for good or only to see what follows.
use super::{formula::is_input, plan, store::Live};
use crate::{checked, Result};
use knotrail::{
    compute::{Evolved, Refusal},
    snapshot::{Error, Id},
};
use serde_json::{json, Map, Value};
use std::collections::BTreeMap;

/// The parts of a status that a result consists of.
mod field {
    pub const OPERATIONS: &str = "operations";
    pub const NAME: &str = "name";
    pub const ID: &str = "id";
    pub const VALUE: &str = "value";
    pub const WAITS_FOR: &str = "waits_for";
}
/// News, or a change to what was said before. Operations are named by their
/// name or ID.
pub enum Change<'a> {
    /// Run the next tick with new values for some inputs.
    Observe(Vec<(&'a str, f64)>),
    /// Replace a result at a tick.
    Correct(u64, &'a str, f64),
    /// Take a correction back.
    Uncorrect(u64, &'a str),
    /// Let an observation stop counting.
    Withdraw(u64, &'a str),
    /// Let a withdrawn observation count again.
    Reinstate(u64, &'a str),
    /// Take back whatever was corrected or withdrawn at a place.
    Restore(u64, &'a str),
}
impl<'a> Change<'a> {
    /// From values written as NAME=VALUE.
    pub fn observed(values: &[&'a str]) -> Result<Self> {
        let one = |text: &&'a str| {
            let parts = text.split_once(plan::ASSIGN);
            let (name, value) = parts.ok_or_else(|| format!("expected NAME=VALUE, not {text}"))?;
            Ok((name, number(value)?))
        };
        Ok(Self::Observe(
            values.iter().map(one).collect::<Result<_>>()?,
        ))
    }
}
pub fn number(text: &str) -> Result<f64> {
    let value = text.parse::<f64>().ok().filter(|value| value.is_finite());
    value.ok_or_else(|| format!("expected a number, not {text}"))
}
/// The steps of a change, and the first tick that they are about.
type Done = (Vec<Evolved>, u64);
impl Live {
    /// Make a change and save it.
    pub fn change(&mut self, change: &Change<'_>) -> Result<Value> {
        let (steps, tick) = self.apply(change)?;
        self.finish(&steps, tick)
    }
    /// What would be different at the last tick after some changes, one after
    /// another. Nothing is saved.
    pub fn suppose(mut self, changes: &[Change<'_>]) -> Result<Value> {
        let before = self.status(None)?;
        for change in changes {
            self.apply(change)?;
        }
        let after = self.status(None)?;
        Ok(json!({
            "ticks": after["ticks"],
            "changed": differences(&before, &after),
        }))
    }
    fn apply(&mut self, change: &Change<'_>) -> Result<Done> {
        match change {
            Change::Observe(values) => self.observe(values),
            Change::Correct(tick, node, value) => self.correct(*tick, node, Some(*value)),
            Change::Uncorrect(tick, node) => self.correct(*tick, node, None),
            Change::Withdraw(tick, node) => {
                let step = self.count(*tick, node, false)?;
                Ok((vec![step.ok_or_else(|| unobserved(node, *tick))?], *tick))
            }
            Change::Reinstate(tick, node) => {
                let step = self.count(*tick, node, true)?;
                Ok((vec![step.ok_or_else(|| unobserved(node, *tick))?], *tick))
            }
            Change::Restore(tick, node) => {
                let (mut steps, _) = self.correct(*tick, node, None)?;
                // A place without an observation has none to reinstate.
                steps.extend(self.count(*tick, node, true)?);
                Ok((steps, *tick))
            }
        }
    }
    /// Whether an observation counts. None if there is no such observation.
    fn count(&mut self, tick: u64, node: &str, counts: bool) -> Result<Option<Evolved>> {
        let id = self.find(node)?.id;
        let (evolution, store) = (&mut self.evolution, &mut self.store);
        let evolved = match counts {
            true => evolution.reinstate(store, tick, id),
            false => evolution.withdraw(store, tick, id),
        };
        match evolved {
            Err(Refusal::Graph(Error::Missing)) => Ok(None),
            evolved => checked(evolved).map(Some),
        }
    }
    fn correct(&mut self, tick: u64, node: &str, value: Option<f64>) -> Result<Done> {
        self.expect_tick(tick)?;
        let id = self.find(node)?.id;
        let evolved = self.evolution.intervene(&mut self.store, tick, id, value);
        Ok((vec![checked(evolved)?], tick))
    }
    fn observe(&mut self, values: &[(&str, f64)]) -> Result<Done> {
        let mut observed: BTreeMap<Id, f64> = BTreeMap::new();
        for (input, value) in values {
            let node = self.find(input)?;
            if !is_input(&node) {
                return Err(format!(
                    "{input} is not an input. Use correct to replace it"
                ));
            }
            if observed.insert(node.id, *value).is_some() {
                return Err(format!("{input} has two values"));
            }
        }
        let evolved = checked(self.evolution.observe(&mut self.store, observed))?;
        Ok((vec![evolved], self.evolution.session().ticks() - 1))
    }
}
fn unobserved(node: &str, tick: u64) -> String {
    format!("nothing was observed for {node} at tick {tick}")
}
/// Operations whose value or waiting differs between two statuses.
fn differences(before: &Value, after: &Value) -> Vec<Value> {
    let each = |status: &Value| -> BTreeMap<String, Value> {
        let operations = status[field::OPERATIONS].as_array().into_iter().flatten();
        let key = |o: &Value| Some((o[field::ID].as_str()?.to_string(), o.clone()));
        operations.filter_map(key).collect()
    };
    let (before, after) = (each(before), each(after));
    let one = |(id, now): (&String, &Value)| {
        let old = before.get(id)?;
        (state(old) != state(now)).then(|| {
            json!({
                field::ID: id, field::NAME: now[field::NAME],
                "before": state(old), "after": state(now),
            })
        })
    };
    after.iter().filter_map(one).collect()
}
/// A value, or the names of what is missing. The tick at which something is
/// missed says nothing, because each new tick misses it again.
fn state(operation: &Value) -> Value {
    let mut state = Map::new();
    if let Some(value) = operation.get(field::VALUE) {
        state.insert(field::VALUE.into(), value.clone());
    }
    if let Some(waits) = operation.get(field::WAITS_FOR).and_then(Value::as_array) {
        let names = waits.iter().map(|wait| wait[field::NAME].clone());
        state.insert(field::WAITS_FOR.into(), names.collect());
    }
    Value::Object(state)
}
