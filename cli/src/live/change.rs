//! What can be told to a live graph, for good or only to see what follows.
use super::{
    formula::{is_input, Formulas},
    plan,
    store::Live,
    told,
    view::View,
};
use crate::Result;
use knotrail::{
    compute::{Absent, Evolution, EvolutionProbe, Evolved, Refusal, Session},
    ordered2::Store,
    snapshot::Id,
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
type Outcome = std::result::Result<Evolved, Refusal<String>>;

/// What an evolution and a probe of one have in common.
trait Learns {
    fn session(&self) -> &Session<Formulas>;
    fn observe(&mut self, store: &mut Store<'_>, values: BTreeMap<Id, f64>) -> Outcome;
    fn intervene(&mut self, store: &mut Store<'_>, at: Place, value: Option<f64>) -> Outcome;
    fn count(&mut self, store: &mut Store<'_>, at: Place, counts: bool) -> Outcome;
}
type Place = (u64, Id);
macro_rules! learns {
    ($subject:ty) => {
        impl Learns for $subject {
            fn session(&self) -> &Session<Formulas> {
                // Also what a probe reads.
                Evolution::session(self)
            }
            fn observe(&mut self, store: &mut Store<'_>, values: BTreeMap<Id, f64>) -> Outcome {
                self.observe(store, values)
            }
            fn intervene(
                &mut self,
                store: &mut Store<'_>,
                (tick, id): Place,
                value: Option<f64>,
            ) -> Outcome {
                self.intervene(store, tick, id, value)
            }
            fn count(&mut self, store: &mut Store<'_>, (tick, id): Place, counts: bool) -> Outcome {
                match counts {
                    true => self.reinstate(store, tick, id),
                    false => self.withdraw(store, tick, id),
                }
            }
        }
    };
}
learns!(Evolution<Formulas>);
learns!(EvolutionProbe<'_, Formulas>);

impl Live {
    /// Make a change and save it.
    pub fn change(&mut self, change: &Change<'_>) -> Result<Value> {
        let (steps, tick) = Subject {
            learner: &mut self.evolution,
            store: &mut self.store,
        }
        .apply(change)?;
        self.finish(&steps, tick)
    }
    /// What would be different at the last tick after some changes, one after
    /// another. All of them are taken back.
    pub fn suppose(&mut self, changes: &[Change<'_>]) -> Result<Value> {
        let before = self.status(None)?;
        let store = &mut self.store;
        self.evolution.probe(|learner| {
            let mut subject = Subject { learner, store };
            for change in changes {
                subject.apply(change)?;
            }
            let after = subject.view().status(None)?;
            Ok(json!({ "changed": differences(&before, &after) }))
        })
    }
}
/// Whatever a change is made to, with the graphs that it follows.
struct Subject<'a, L> {
    learner: &'a mut L,
    store: &'a mut Store<'static>,
}
impl<L: Learns> Subject<'_, L> {
    fn view(&self) -> View<'_> {
        View {
            session: self.learner.session(),
            store: self.store,
        }
    }
    /// A refusal in words, with the name of an operation that refused.
    fn named(&self, outcome: Outcome) -> Result<Evolved> {
        let name = |id: Id| {
            let node = self.view().find(&id.to_string());
            node.map_or(id.to_string(), |node| {
                super::formula::name(&node).to_string()
            })
        };
        outcome.or_else(|refusal| match refusal {
            Refusal::Operation { node, tick, error } => {
                Err(format!("{} refused at tick {tick}: {error}", name(node)))
            }
            other => told(Err(other)),
        })
    }
    fn apply(&mut self, change: &Change<'_>) -> Result<Done> {
        match change {
            Change::Observe(values) => self.observe(values),
            Change::Correct(tick, node, value) => self.correct(*tick, node, Some(*value)),
            Change::Uncorrect(tick, node) => self.correct(*tick, node, None),
            Change::Withdraw(tick, node) => self.judge(*tick, node, false),
            Change::Reinstate(tick, node) => self.judge(*tick, node, true),
            Change::Restore(tick, node) => {
                let (mut steps, _) = self.correct(*tick, node, None)?;
                // A place without an observation has none to reinstate.
                steps.extend(self.count(*tick, node, true)?);
                Ok((steps, *tick))
            }
        }
    }
    fn judge(&mut self, tick: u64, node: &str, counts: bool) -> Result<Done> {
        let step = self.count(tick, node, counts)?;
        let step = step.ok_or_else(|| format!("nothing was observed for {node} at tick {tick}"))?;
        Ok((vec![step], tick))
    }
    /// Whether an observation counts. None if there is no such observation.
    fn count(&mut self, tick: u64, node: &str, counts: bool) -> Result<Option<Evolved>> {
        let id = self.view().find(node)?.id;
        match self.learner.count(self.store, (tick, id), counts) {
            Err(Refusal::Absent(Absent::Observation { .. })) => Ok(None),
            evolved => self.named(evolved).map(Some),
        }
    }
    fn correct(&mut self, tick: u64, node: &str, value: Option<f64>) -> Result<Done> {
        self.view().expect_tick(tick)?;
        let id = self.view().find(node)?.id;
        let evolved = self.learner.intervene(self.store, (tick, id), value);
        Ok((vec![self.named(evolved)?], tick))
    }
    fn observe(&mut self, values: &[(&str, f64)]) -> Result<Done> {
        let mut observed: BTreeMap<Id, f64> = BTreeMap::new();
        for (input, value) in values {
            let node = self.view().find(input)?;
            if !is_input(&node) {
                return Err(format!(
                    "{input} is not an input. Use correct to replace it"
                ));
            }
            if observed.insert(node.id, *value).is_some() {
                return Err(format!("{input} has two values"));
            }
        }
        let evolved = self.learner.observe(self.store, observed);
        let evolved = self.named(evolved)?;
        Ok((vec![evolved], self.learner.session().ticks() - 1))
    }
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
