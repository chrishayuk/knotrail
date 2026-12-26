//! Running both versions on the same observations.
use super::{boundary::Boundary, Contract};
use crate::{
    compute::{Evaluation, Limits, Operations, Refusal, Session, Status},
    ordered2::{wire::Writer, Graph},
    snapshot::{pin, Error, Id, Pin},
};
use std::collections::{BTreeMap, BTreeSet};

/// Leads what a version is the digest of.
const VERSION: &[u8] = b"knotrail.substitution.panel.1";

/// Accepts a replacement if everything that reads the region, and whatever
/// else is watched, sees the same after each of some observations.
///
/// Values are compared by [identity](Operations::identity). Waiting at the
/// same time counts as equal. A use that now reads another port counts as
/// different, because only the consumer knows what a port gives.
pub struct Panel<O: Operations, F> {
    /// Makes the operations for a run. Both versions get their own.
    pub operations: F,
    /// Bounds for each run.
    pub limits: Limits,
    /// What to observe, tick by tick.
    pub observations: Vec<Vec<(Id, O::Value)>>,
    /// Occurrences to compare besides uses of the region, such as results that
    /// nothing reads. Both versions must have them.
    pub watched: BTreeSet<Id>,
}
/// Something that can look different.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Point {
    /// What this use reads from the region.
    Use(Id),
    /// The result of this watched occurrence.
    Occurrence(Id),
}
/// What there was to see at a point.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Seen {
    /// Port that is read, or zero for a watched occurrence.
    pub port: u32,
    /// Identity of the value, or None while it waits.
    pub value: Option<Pin>,
}
/// Everything seen, tick by tick.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Behaviour(pub Vec<BTreeMap<Point, Seen>>);
impl Behaviour {
    /// The first tick and point at which two versions differ.
    pub fn first_difference(&self, other: &Self) -> Option<(u64, Point)> {
        let ticks = (0..).zip(self.0.iter().zip(&other.0));
        ticks.into_iter().find_map(|(tick, (a, b))| {
            let points: BTreeSet<&Point> = a.keys().chain(b.keys()).collect();
            let point = points.into_iter().find(|p| a.get(p) != b.get(p))?;
            Some((tick, *point))
        })
    }
}
impl<O: Operations<Value: Clone>, F: Fn() -> O> Contract for Panel<O, F> {
    type Evidence = Behaviour;
    type Error = Refusal<O::Error>;
    fn version(&self) -> Pin {
        let ops = (self.operations)();
        let mut w = Writer::new();
        w.raw(VERSION);
        w.raw(&ops.version());
        w.u64(self.watched.len() as u64);
        self.watched.iter().for_each(|id| w.u64(*id));
        for tick in &self.observations {
            w.u64(tick.len() as u64);
            for (id, value) in tick {
                w.u64(*id);
                w.raw(&ops.identity(value));
            }
        }
        pin(&w.finish())
    }
    fn observe(
        &self,
        graph: &Graph<'_>,
        boundary: &Boundary,
    ) -> Result<Behaviour, Refusal<O::Error>> {
        let uses = boundary.outputs.iter();
        let mut points: Vec<(Point, Id, u32)> = uses
            .map(|e| (Point::Use(e.edge), e.target, e.port))
            .collect();
        points.extend(
            self.watched
                .iter()
                .map(|id| (Point::Occurrence(*id), *id, 0)),
        );
        // With nothing to compare, anything would pass.
        if points.is_empty() || self.observations.is_empty() {
            return Err(Error::Unsupported.into());
        }
        let mut session = Session::new((self.operations)(), graph, self.limits)?;
        session.set_evaluation(Evaluation::OnDemand);
        let mut seen = vec![];
        for (tick, values) in (0..).zip(&self.observations) {
            session.observe(graph, values.iter().cloned())?;
            session.demand(graph, tick, points.iter().map(|(_, id, _)| *id))?;
            let read = |&(point, id, port): &(Point, Id, u32)| {
                let value = match session.status(tick, id).ok_or(Error::Missing)? {
                    Status::Value(value) => Some(session.operations().identity(value)),
                    Status::Pending(_) => None,
                };
                Ok((point, Seen { port, value }))
            };
            seen.push(points.iter().map(read).collect::<Result<_, Error>>()?);
        }
        Ok(Behaviour(seen))
    }
    fn accepts(&self, original: &Behaviour, candidate: &Behaviour) -> bool {
        original == candidate
    }
    fn encode(&self, evidence: &Behaviour) -> Vec<u8> {
        let mut w = Writer::new();
        for tick in &evidence.0 {
            w.u64(tick.len() as u64);
            for (point, seen) in tick {
                let (kind, id) = match point {
                    Point::Use(id) => (0, id),
                    Point::Occurrence(id) => (1, id),
                };
                w.byte(kind);
                w.u64(*id);
                w.u32(seen.port);
                w.byte(seen.value.is_some().into());
                w.raw(&seen.value.unwrap_or_default());
            }
        }
        w.finish()
    }
}
