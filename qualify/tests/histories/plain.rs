//! A plain evaluator: one recursion over the test's own graph, tick by tick.
//!
//! It uses nothing of the engine to decide what to compute. It does every
//! occurrence at every tick from the evidence, each time from nothing.
use crate::model::{Kind, Model, Node, Use, MODULUS};
use knotrail::{
    compute::Wait,
    snapshot::{Id, Pin},
};
use std::collections::{BTreeMap, BTreeSet};

/// A tick and an occurrence.
pub type Place = (u64, Id);

/// Everything that came from outside the graph.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Evidence {
    /// What was observed at each tick, withdrawn or not.
    pub observed: Vec<BTreeMap<Id, u64>>,
    /// Observations that do not count now.
    pub withdrawn: BTreeSet<Place>,
    /// Values put in the place of results.
    pub replaced: BTreeMap<Place, u64>,
}
impl Evidence {
    pub fn ticks(&self) -> u64 {
        self.observed.len() as u64
    }
    pub fn recorded(&self, (tick, node): Place) -> Option<u64> {
        self.observed.get(tick as usize)?.get(&node).copied()
    }
    /// The observation that counts at a place.
    pub fn counted(&self, place: Place) -> Option<u64> {
        let value = self.recorded(place)?;
        (!self.withdrawn.contains(&place)).then_some(value)
    }
}
/// Where an occurrence stands at a tick.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Stand {
    Value(u64),
    Pending(Vec<Wait>),
}
/// What a use gave its reader.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Got {
    /// A tick before the first one.
    Before,
    Value(u64),
    Pending,
}
impl Got {
    fn value(&self) -> Option<u64> {
        match self {
            Self::Value(value) => Some(*value),
            Self::Before | Self::Pending => None,
        }
    }
}
/// How an input came about, for the uses of an audit that depend on it. The
/// test cannot work that out itself, so a cold session tells.
pub type Histories<'a> = &'a dyn Fn(Place) -> Option<Pin>;

pub struct Plain<'a> {
    model: &'a Model,
    evidence: &'a Evidence,
    histories: Histories<'a>,
    done: BTreeMap<Place, Stand>,
}
impl<'a> Plain<'a> {
    pub fn new(model: &'a Model, evidence: &'a Evidence, histories: Histories<'a>) -> Self {
        Self::after(model, evidence, histories, BTreeMap::new())
    }
    /// Go on from what earlier ticks gave, which may have had another graph.
    pub fn after(
        model: &'a Model,
        evidence: &'a Evidence,
        histories: Histories<'a>,
        done: BTreeMap<Place, Stand>,
    ) -> Self {
        Self {
            model,
            evidence,
            histories,
            done,
        }
    }
    /// Every occurrence at every tick.
    pub fn all(mut self) -> BTreeMap<Place, Stand> {
        for tick in 0..self.evidence.ticks() {
            self = self.tick(tick);
        }
        self.done()
    }
    /// Every occurrence at one tick.
    pub fn tick(mut self, tick: u64) -> Self {
        for node in self.model.nodes.keys() {
            self.stand((tick, *node));
        }
        self
    }
    pub fn done(self) -> BTreeMap<Place, Stand> {
        self.done
    }
    /// What a use reads when its owner is computed at a tick.
    fn got(&mut self, tick: u64, edge: &Use) -> Got {
        match tick.checked_sub(edge.delay) {
            None => Got::Before,
            Some(earlier) => match self.stand((earlier, edge.target)) {
                Stand::Value(value) => Got::Value(value),
                Stand::Pending(_) => Got::Pending,
            },
        }
    }
    fn stand(&mut self, place: Place) -> Stand {
        if let Some(stand) = self.done.get(&place) {
            return stand.clone();
        }
        let stand = match self.evidence.replaced.get(&place) {
            Some(value) => Stand::Value(*value),
            None => self.compute(place),
        };
        self.done.insert(place, stand.clone());
        stand
    }
    fn compute(&mut self, (tick, id): Place) -> Stand {
        let node = &self.model.nodes[&id];
        let got: Vec<Got> = node.uses.iter().map(|edge| self.got(tick, edge)).collect();
        let read = || node.uses.iter().zip(&got);
        let is_stuck = |(edge, got): &(&Use, &Got)| **got == Got::Pending && !edge.maybe;
        let stuck: Vec<Wait> = read()
            .filter(is_stuck)
            .map(|(e, _)| Wait::Use(e.id))
            .collect();
        if !stuck.is_empty() {
            return Stand::Pending(stuck);
        }
        let observed = self.evidence.counted((tick, id));
        let waits = waits(node, &got, observed);
        if !waits.is_empty() {
            return Stand::Pending(waits);
        }
        let values = || got.iter().filter_map(Got::value);
        let weighted = || read().filter_map(|(e, got)| Some(e.weight * got.value()?));
        let result: u64 = match node.kind {
            Kind::Sum | Kind::Needs => weighted().sum(),
            Kind::Max => values().max().unwrap_or(0),
            Kind::First => {
                let mut terms = weighted().map(|term| term % MODULUS);
                terms.find(|term| *term != 0).unwrap_or(0)
            }
            Kind::Quorum => values().count() as u64 + values().sum::<u64>(),
            Kind::Audit => {
                let told = |(edge, got): (&Use, &Got)| self.told(tick, edge, got);
                read().map(told).sum()
            }
        };
        Stand::Value((result + observed.unwrap_or(0)) % MODULUS)
    }
    /// What an audit takes from one input.
    fn told(&self, tick: u64, edge: &Use, got: &Got) -> u64 {
        let history = match (tick.checked_sub(edge.delay), edge.alone) {
            (Some(earlier), false) => (self.histories)((earlier, edge.target)),
            _ => None,
        };
        match history {
            Some(pin) => pin[0].into(),
            None => got.value().unwrap_or(0),
        }
    }
}
/// What an occurrence says it waits for, once none of its inputs holds it up.
fn waits(node: &Node, got: &[Got], observed: Option<u64>) -> Vec<Wait> {
    let arrived = got.iter().filter(|got| got.value().is_some()).count() as u64;
    let missing = node
        .uses
        .iter()
        .zip(got)
        .filter(|(_, got)| **got == Got::Pending);
    match node.kind {
        Kind::Needs if observed.is_none() => vec![Wait::Observation],
        Kind::Quorum if arrived < node.needed => missing.map(|(e, _)| Wait::Use(e.id)).collect(),
        _ => vec![],
    }
}
