//! What one result rests on.
use super::{
    meter::Meter,
    step::{Context, Fresh, Step},
    Absent, Dependence, Operations, Read, Refusal, Session, Topic,
};
use crate::{
    ordered2::{Graph, Maps, Occurrence},
    Error, Id,
};
use std::collections::BTreeMap;

/// Everything that one result, or the waiting for one, rests on directly. To
/// go further back, ask the same about its [uses](Basis::uses).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct Basis {
    /// A value was supplied in place of the operation. Then nothing else counts.
    pub is_replaced: bool,
    /// A value was observed for the occurrence at this tick.
    pub is_observed: bool,
    /// Every use, in slot order.
    pub uses: Vec<Used>,
    /// The occurrences found under each topic that the operation watches. An
    /// empty list means that the result rests on there being none.
    pub found: BTreeMap<Topic, Vec<Id>>,
}
/// One use and what it gave the operation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Used {
    /// The use, by edge ID.
    pub edge: Id,
    /// The occurrence it reads.
    pub node: Id,
    /// The tick it reads. None if that lies before the first one.
    pub tick: Option<u64>,
    /// What was there.
    pub given: Given,
    /// Whether the operation is known not to have looked at it, neither to
    /// select others nor in its run. The result would be the same with any other
    /// value there. False if it is not known, as for results that were saved
    /// and for operations that wait.
    pub is_unread: bool,
}
/// What a use gave the operation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Given {
    /// A result, and whether the operation depends on more than its value.
    Value(Dependence),
    /// Something that still waits.
    Pending,
    /// Nothing yet, because there was no such tick or no such occurrence then.
    BeforeStart,
    /// Nothing, because the operation did not select this candidate.
    Blocked,
}
impl<O: Operations> Session<O> {
    /// What a current result rests on, or None if there is none. **None can also mean that it
    /// is [lost](super::Status::Lost),** which [`Session::status`] tells apart. No operation
    /// runs. Its [`Operations::select`] is asked again, and nothing of this
    /// counts towards a [budget](super::Budget).
    ///
    /// Refuses with [`Absent::Result`] if a result that it read was
    /// [released](Session::release).
    pub fn basis(
        &self,
        graph: &Graph<'_>,
        tick: u64,
        node: Id,
    ) -> Result<Option<Basis>, Refusal<O::Error>> {
        self.follow(graph)?;
        let place = (tick, node);
        let Some(kept) = self.state().current(place) else {
            return Ok(None);
        };
        let graphs = self.graphs(graph);
        let context = Context {
            meter: &Meter::default(),
            ..self.context(&graphs)
        };
        let fresh = Fresh::new();
        let ready = match context.look(&fresh, place)? {
            Step::Ready(ready) => ready,
            Step::Done(_) => {
                return Ok(Some(Basis {
                    is_replaced: true,
                    ..Basis::default()
                }))
            }
            Step::Needs(places) => {
                let released = places.first().map(|(tick, node)| Absent::Result {
                    node: *node,
                    tick: *tick,
                });
                return Err(released.map_or(Error::Missing.into(), Refusal::Absent));
            }
        };
        let mut uses = Vec::with_capacity(ready.inputs.len());
        for (slot, input) in ready.inputs.iter().enumerate() {
            let edge = &input.edge;
            let at = tick.checked_sub(self.operations().delay(edge));
            let given = match (input.given(), at) {
                (Read::Value(_), Some(at)) => {
                    let target = graphs.at(at)?.node(edge.target)?;
                    Given::Value(self.operations().dependence(edge, &target))
                }
                (Read::Pending, _) => Given::Pending,
                (Read::Blocked, _) => Given::Blocked,
                (Read::BeforeStart | Read::Value(_), _) => Given::BeforeStart,
            };
            uses.push(Used {
                edge: edge.id,
                node: edge.target,
                tick: at,
                given,
                is_unread: !ready.is_consulted(slot)
                    && kept.seen.as_ref().is_some_and(|seen| seen.is_unread(slot)),
            });
        }
        let ids = |nodes: &Vec<Occurrence<'_>>| nodes.iter().map(|n| n.id).collect();
        let found = ready.found().iter();
        Ok(Some(Basis {
            is_replaced: false,
            is_observed: ready.is_observed(),
            uses,
            found: found.map(|(topic, nodes)| (*topic, ids(nodes))).collect(),
        }))
    }
}
