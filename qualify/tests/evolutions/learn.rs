//! A plain evaluator that learns: it computes each tick on its own graph and
//! applies what the editors propose to get the graph of the next tick.
use crate::{
    lessons::{proposed, taught, Lessons},
    model::Model,
    plain::{Evidence, Histories, Place, Plain, Stand},
    script::Act,
};
use std::collections::BTreeMap;

const STRANDED: &str = "evidence names an occurrence that the graph of its tick lacks";
const NOT_THERE: &str = "the change names a tick or an occurrence that is not there";
const NOTHING_TO_TAKE: &str = "there is nothing of that kind to take away or bring back";

/// Everything that follows from a first graph and the evidence.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Learned {
    /// The graph each tick runs on, and last the one for the next tick.
    pub models: Vec<Model>,
    pub stands: BTreeMap<Place, Stand>,
}
impl Learned {
    pub fn tip(&self) -> &Model {
        &self.models[self.models.len() - 1]
    }
}
/// Run every tick in turn, or say why the evidence cannot be followed.
pub fn learn(
    first: &Model,
    evidence: &Evidence,
    lessons: &Lessons,
    histories: Histories<'_>,
) -> Result<Learned, &'static str> {
    let mut models = vec![first.clone()];
    let mut stands = BTreeMap::new();
    for tick in 0..evidence.ticks() {
        let model = &models[tick as usize];
        let named = evidence.observed[tick as usize].keys();
        let replaced = evidence.replaced.keys().filter(|place| place.0 == tick);
        let mut named = named.chain(replaced.map(|(_, node)| node));
        if !named.all(|node| model.nodes.contains_key(node)) {
            return Err(STRANDED);
        }
        stands = Plain::after(model, evidence, histories, stands)
            .tick(tick)
            .done();
        let mut batch = vec![];
        for editor in lessons.keys().filter(|id| model.nodes.contains_key(id)) {
            if let Some(Stand::Value(value)) = stands.get(&(tick, *editor)) {
                batch.extend(proposed(lessons, *editor, *value).iter().cloned());
            }
        }
        let next = taught(model, &batch)?;
        models.push(next);
    }
    Ok(Learned { models, stands })
}
/// The evidence and the first graph after a change, if the change makes
/// sense where it is made. Whether the graphs can then be learned is another
/// question.
pub fn admitted(
    evidence: &Evidence,
    base: usize,
    learned: &Learned,
    act: &Act,
) -> Result<(Evidence, usize), &'static str> {
    let mut next = evidence.clone();
    let is_at = |tick: u64, node: &u64| {
        let model = learned.models.get(tick as usize);
        tick < evidence.ticks() && model.is_some_and(|model| model.nodes.contains_key(node))
    };
    let unless = |is_fine: bool, why: &'static str| if is_fine { Ok(()) } else { Err(why) };
    match act {
        Act::Observe(values) => {
            let tip = learned.tip();
            unless(values.keys().all(|n| tip.nodes.contains_key(n)), NOT_THERE)?;
            next.observed.push(values.clone());
        }
        Act::Intervene { tick, node, value } => {
            unless(is_at(*tick, node), NOT_THERE)?;
            // Taking away what is not there is accepted and changes nothing.
            match value {
                Some(value) => next.replaced.insert((*tick, *node), *value),
                None => next.replaced.remove(&(*tick, *node)),
            };
        }
        // Both are accepted wherever something was observed, and change
        // nothing if it is already so.
        Act::Withdraw { tick, node } => {
            unless(evidence.recorded((*tick, *node)).is_some(), NOTHING_TO_TAKE)?;
            next.withdrawn.insert((*tick, *node));
        }
        Act::Reinstate { tick, node } => {
            unless(evidence.recorded((*tick, *node)).is_some(), NOTHING_TO_TAKE)?;
            next.withdrawn.remove(&(*tick, *node));
        }
        Act::Rebase(to) => return Ok((next, *to)),
    }
    Ok((next, base))
}
