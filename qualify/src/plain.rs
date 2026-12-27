//! Every result by one loop over the graph, without the engine.
use knotrail::{
    compute::{Call, Dependence, Input, Operations, Read},
    ordered2::{Graph, Occurrence, Row},
    snapshot::{Error, Id, Pin},
};
use std::{collections::BTreeMap, fmt};

/// Why a plain run gave no results.
#[derive(Debug, PartialEq, Eq)]
pub enum Unrun<E> {
    /// The graph could not be read.
    Graph(Error),
    /// The uses form a cycle.
    Cycle,
    /// The operation needs something that only the engine does.
    Unsupported(Id),
    /// The operation refused.
    Refused(Id, E),
}
impl<E> From<Error> for Unrun<E> {
    fn from(e: Error) -> Self {
        Self::Graph(e)
    }
}
impl<E: fmt::Debug> fmt::Display for Unrun<E> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "a plain run gave no results: {self:?}")
    }
}
impl<E: fmt::Debug> std::error::Error for Unrun<E> {}

/// Operations with the inputs of each before it. Ties go to the lower ID.
pub fn order(graph: &Graph<'_>) -> Result<Vec<Id>, Error> {
    let rows = graph.rows()?;
    let mut order = vec![];
    let mut is_done: BTreeMap<Id, bool> = BTreeMap::new();
    for start in graph.nodes()? {
        let mut path = vec![(start.id, 0)];
        while let Some((id, slot)) = path.pop() {
            if slot == 0 && is_done.get(&id) == Some(&true) {
                continue;
            }
            let row = rows.row(id)?;
            match row.uses().get(slot) {
                Some(edge) => {
                    is_done.insert(id, false);
                    path.push((id, slot + 1));
                    match is_done.get(&edge.target) {
                        Some(true) => {}
                        Some(false) => return Err(Error::Invalid),
                        None => path.push((edge.target, 0)),
                    }
                }
                None => {
                    is_done.insert(id, true);
                    order.push(id);
                }
            }
        }
    }
    Ok(order)
}
/// Compute everything. `histories` gives the provenance of an input to uses
/// that depend on it, since nothing here works that out.
pub fn run<O: Operations>(
    ops: &O,
    graph: &Graph<'_>,
    observed: &BTreeMap<Id, O::Value>,
    replaced: &BTreeMap<Id, O::Value>,
    histories: impl Fn(Id) -> Option<Pin>,
) -> Result<BTreeMap<Id, O::Value>, Unrun<O::Error>>
where
    O::Value: Clone,
{
    let order = order(graph).map_err(|e| match e {
        Error::Invalid => Unrun::Cycle,
        e => Unrun::Graph(e),
    })?;
    let rows = graph.rows()?;
    let mut values = BTreeMap::new();
    for id in order {
        let value = match replaced.get(&id) {
            Some(value) => value.clone(),
            None => {
                let row = rows.row(id)?;
                one(ops, graph, &row, observed.get(&id), &values, &histories, id)?
            }
        };
        values.insert(id, value);
    }
    Ok(values)
}
fn one<O: Operations>(
    ops: &O,
    graph: &Graph<'_>,
    row: &Row<'_>,
    observed: Option<&O::Value>,
    values: &BTreeMap<Id, O::Value>,
    histories: &impl Fn(Id) -> Option<Pin>,
    id: Id,
) -> Result<O::Value, Unrun<O::Error>> {
    let node: Occurrence<'_> = graph.get(id)?;
    let mut inputs = vec![];
    for edge in row.uses() {
        if ops.delay(edge) != 0 || ops.is_candidate(edge) {
            return Err(Unrun::Unsupported(id));
        }
        let value = values.get(&edge.target).ok_or(Unrun::Cycle)?;
        let history = match ops.dependence(edge, &graph.get(edge.target)?) {
            Dependence::History => histories(edge.target),
            Dependence::Value => None,
        };
        inputs.push(Input::new(*edge, Read::Value(value), history));
    }
    let call = Call::new(node, &inputs, observed);
    let waits = ops.waits(&call).map_err(|e| Unrun::Refused(id, e))?;
    if !ops.watches(&node).is_empty() || !waits.is_empty() {
        return Err(Unrun::Unsupported(id));
    }
    ops.run(call).map_err(|e| Unrun::Refused(id, e))
}
