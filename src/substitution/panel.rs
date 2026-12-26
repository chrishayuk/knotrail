//! Running both versions on the same observations.
use super::{boundary::Part, Contract};
use crate::{
    compute::{Evaluation, Limits, Operations, Refusal, Session, Status},
    ordered2::{wire::Writer, Graph},
    snapshot::{pin, Error, Id, Pin},
};
use std::collections::{BTreeMap, BTreeSet};

/// Leads what a version is the digest of.
const VERSION: &[u8] = b"knotrail.substitution.panel.1";

/// How much of the graph a [`Panel`] runs and compares.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Scope {
    /// Runs every operation of both versions and compares the result of every
    /// occurrence outside the region.
    #[default]
    Graph,
    /// Runs only what readers of the region need, and compares what they read.
    ///
    /// This is enough if every operation depends on the values and ports that
    /// it reads and on nothing else. One that looks at
    /// [the history](crate::compute::Input::history) or the target of a use can
    /// notice a replacement that this accepts. Parts of the replacement that
    /// nothing reads do not run, so they may refuse later.
    Readers,
}
/// Accepts a replacement if nothing outside the region gives another result,
/// and nothing that is watched does, after each of some observations.
///
/// Values are compared by [identity](Operations::identity). Waiting at the
/// same time counts as equal. A use that now reads another port counts as
/// different, because only the consumer knows what a port gives. An operation
/// that refuses in either version ends the trial without a verdict.
pub struct Panel<O: Operations, F> {
    /// Makes the operations for a run. Both versions get their own.
    pub operations: F,
    /// Bounds for each run.
    pub limits: Limits,
    /// What to observe, tick by tick.
    pub observations: Vec<Vec<(Id, O::Value)>>,
    /// How much to run and compare.
    pub scope: Scope,
    /// Occurrences to compare besides those of the scope, such as results in
    /// the region that nothing reads. Both versions must have them.
    pub watched: BTreeSet<Id>,
}
/// Something that can look different.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Point {
    /// What this use reads from the region.
    Use(Id),
    /// The result of this occurrence.
    Occurrence(Id),
}
/// What there was to see at a point.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Seen {
    /// Port that is read, or zero for an occurrence.
    pub port: u32,
    /// Identity of the value, or None while it waits.
    pub value: Option<Pin>,
}
/// Everything seen, tick by tick.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Behaviour(pub Vec<BTreeMap<Point, Seen>>);
impl Behaviour {
    /// The first tick and point at which two versions differ. What only one of
    /// them has counts as different.
    pub fn first_difference(&self, other: &Self) -> Option<(u64, Point)> {
        let nothing = BTreeMap::new();
        let ticks = 0..self.0.len().max(other.0.len());
        (0..).zip(ticks).find_map(|(tick, at)| {
            let [a, b] = [self, other].map(|side| side.0.get(at).unwrap_or(&nothing));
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
        w.byte(match self.scope {
            Scope::Graph => 0,
            Scope::Readers => 1,
        });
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
    fn observe(&self, graph: &Graph<'_>, part: &Part) -> Result<Behaviour, Refusal<O::Error>> {
        let uses = part.boundary.outputs.iter();
        let mut points: Vec<(Point, Id, u32)> = uses
            .map(|e| (Point::Use(e.edge), e.target, e.port))
            .collect();
        let mut others = self.watched.clone();
        // Nothing depends on the region, so anything would pass.
        if (points.is_empty() && others.is_empty()) || self.observations.is_empty() {
            return Err(Error::Unsupported.into());
        }
        if self.scope == Scope::Graph {
            let all = graph.nodes()?.into_iter().map(|node| node.id);
            others.extend(all.filter(|id| !part.region.contains(id)));
        }
        points.extend(others.iter().map(|id| (Point::Occurrence(*id), *id, 0)));
        let mut session = Session::new((self.operations)(), graph, self.limits)?;
        session.set_evaluation(Evaluation::OnDemand);
        let mut seen = vec![];
        for (tick, values) in (0..).zip(&self.observations) {
            session.observe(graph, values.iter().cloned())?;
            match self.scope {
                Scope::Graph => session.settle(graph)?,
                Scope::Readers => session.demand(graph, tick, points.iter().map(|p| p.1))?,
            };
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
