//! What all results should be at one state of the graph and its replacements.
use crate::{
    engine::{measured, Cost},
    plain::{self, Unrun},
    Outcome, Subject,
};
use knotrail::{
    compute::{Codec, Evaluation, Operations, Session},
    ordered2::{Graph, Store},
    snapshot::{Id, Pin},
};
use std::{collections::BTreeMap, fmt::Debug};

/// A state that a session can be in.
#[derive(Clone)]
pub(crate) struct State<V> {
    pub tip: Pin,
    pub replaced: BTreeMap<Id, V>,
}
pub(crate) struct Truth<O: Operations> {
    pub values: BTreeMap<Id, O::Value>,
    pub bytes: BTreeMap<Id, Vec<u8>>,
    /// Knows causes and provenance.
    pub cold: Session<O>,
    pub cold_cost: Cost,
    pub plain_cost: Cost,
}
/// A cold session at a state, or why there is none.
fn start<O: Operations, C>(
    subject: &Subject<'_, O, C>,
    graph: &Graph<'_>,
    state: &State<O::Value>,
) -> Result<(Session<O>, u64), String>
where
    O::Value: Clone,
    O::Error: Debug,
{
    let ops = (subject.operations)();
    let refused = |e: &dyn Debug| format!("a cold session refused: {e:?}");
    let mut cold = Session::new(ops, graph, subject.options.clone()).map_err(|e| refused(&e))?;
    // Everything supplied is known before anything runs, so each runs once.
    cold.change_options(|o| o.evaluation = Evaluation::OnDemand);
    let trace = cold.observe(graph, subject.observed.iter().cloned());
    trace.map_err(|e| refused(&e))?;
    for (id, value) in &state.replaced {
        let trace = cold.intervene(graph, 0, *id, Some(value.clone()));
        trace.map_err(|e| refused(&e))?;
    }
    let trace = cold.settle(graph).map_err(|e| refused(&e))?;
    cold.change_options(|o| o.evaluation = Evaluation::Eager);
    let ran = trace.ran();
    Ok((cold, ran as u64))
}
impl<O: Operations> Truth<O>
where
    O::Value: Clone,
    O::Error: Debug,
{
    /// Err explains which of the two runs refused what the other did.
    pub fn find<C: Codec<Value = O::Value>>(
        subject: &Subject<'_, O, C>,
        store: &Store<'_>,
        state: &State<O::Value>,
    ) -> Outcome<Self> {
        let graph = Graph::open(store, state.tip)?;
        let (cold, mut cold_cost) = measured(|| start(subject, &graph, state));
        let (cold, ran) = cold?;
        (cold_cost.examined, cold_cost.ran) = (ran, ran);
        let ops = (subject.operations)();
        let observed = subject.observed.iter().cloned().collect();
        let (values, mut plain_cost) = measured(|| {
            let histories = |id| cold.provenance(0, id);
            plain::run(&ops, &graph, &observed, &state.replaced, histories)
        });
        let values = values.map_err(|e| e.to_string())?;
        plain_cost.ran = (values.len() - state.replaced.len()) as u64;
        plain_cost.examined = values.len() as u64;
        let bytes = values.iter().map(|(id, v)| (*id, subject.encode(v)));
        Ok(Self {
            bytes: bytes.collect(),
            values,
            cold,
            cold_cost,
            plain_cost,
        })
    }
    /// Whether an operation refuses at this state. Any other failure is one of
    /// the suite.
    pub fn is_refused<C>(
        subject: &Subject<'_, O, C>,
        store: &Store<'_>,
        state: &State<O::Value>,
    ) -> Outcome<bool> {
        let graph = Graph::open(store, state.tip)?;
        let ops = (subject.operations)();
        let observed = subject.observed.iter().cloned().collect();
        match plain::run(&ops, &graph, &observed, &state.replaced, |_| None) {
            Ok(_) => Ok(false),
            Err(Unrun::Refused(..)) => Ok(true),
            Err(e) => Err(e.to_string().into()),
        }
    }
}
