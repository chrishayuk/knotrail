//! Running both versions on the same observations.
use super::{Contract, Gap, Rules, Span, Verdict, Version};
use crate::{
    compute::{Evaluation, Operations, Options, Refusal, Session, Status, Trace},
    ordered2::wire::Writer,
    pin, Error, Id, Pin,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt,
};

/// Leads what a version is the digest of.
const VERSION: &[u8] = b"knotrail.substitution.panel.3";
/// Leads the numerical rules in there, if they are declared.
const NUMERICS: u8 = 2;
/// Leads the first tick of the candidate in there, if it is not zero.
const FROM: u8 = 3;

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
/// **What it accepts from one first tick says nothing about another.** A
/// replacement that is taken up later finds no past of its own, so its delayed
/// reads can give something else. Set [`Panel::from`] to the tick at which it
/// will be taken up.
///
/// Values are compared by [identity](Operations::identity), so one bit is a
/// difference. [`Tolerant`](super::Tolerant) allows more. A use that now reads
/// another port counts as different, because only the consumer knows what a port
/// gives. An operation that refuses in either version ends the trial without a
/// verdict.
///
/// One difference rejects, however little else was seen. Agreement accepts only
/// without a [`Gap`]. Waiting at the same time is not a difference, but it shows
/// no value either, so it does not count towards [`Panel::needed`].
pub struct Panel<O: Operations, F> {
    /// Makes the operations for a run. Both versions get their own.
    pub operations: F,
    /// How each run works. It is always on demand.
    pub options: Options,
    /// What to observe, tick by tick.
    pub observations: Vec<Vec<(Id, O::Value)>>,
    /// The first tick that runs on the candidate, as after
    /// [`Session::revise_from`] or in an [`Evolution`](crate::compute::Evolution)
    /// that takes it up then. Before it both versions run on the original. Ticks
    /// from there on are compared, and only they count towards
    /// [`Panel::needed`]. With zero the candidate is there from the start.
    ///
    /// Judge at least as many ticks as the longest delay plus one, and add the
    /// delays of uses that follow one another. Nothing checks that. A running
    /// total can still differ after any number of ticks.
    pub from: u64,
    /// How much to run and compare.
    pub scope: Scope,
    /// Occurrences to compare besides those of the scope, such as results in
    /// the region that nothing reads. Both versions must have them.
    pub watched: BTreeSet<Id>,
    /// In how many ticks each use of the region, and each watched occurrence,
    /// must have a value before agreement is enough. Results outside the region
    /// do not count, since many of them cannot notice a replacement. With zero,
    /// waiting at the same time is enough.
    pub needed: u64,
}
impl<O: Operations, F> Panel<O, F> {
    /// Whether a value there is evidence. The others are only compared.
    fn counts(&self, point: &Point) -> bool {
        match point {
            Point::Use(_) => true,
            Point::Occurrence(id) => self.watched.contains(id),
        }
    }
    /// What this behaviour lacks, if both versions show it. This is the reason
    /// in [`Verdict::Insufficient`], for a program to act on.
    pub fn gap(&self, shared: &Behaviour) -> Option<Gap> {
        let mut values = BTreeMap::<Point, u64>::new();
        for (point, seen) in shared.0.iter().flatten() {
            if self.counts(point) {
                *values.entry(*point).or_default() += u64::from(seen.value.is_some());
            }
        }
        if values.is_empty() {
            return Some(Gap::Nothing);
        }
        let few = values.into_iter().find(|(_, seen)| *seen < self.needed);
        few.map(|(point, seen)| Gap::Values {
            point,
            seen,
            needed: self.needed,
        })
    }
}
/// Something that can look different.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Point {
    /// What this use reads from the region.
    Use(Id),
    /// The result of this occurrence.
    Occurrence(Id),
}
impl fmt::Display for Point {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Use(id) => write!(f, "use {id}"),
            Self::Occurrence(id) => write!(f, "occurrence {id}"),
        }
    }
}
/// What there was to see at a point.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Seen {
    /// Port that is read, or zero for an occurrence.
    pub port: u32,
    /// Identity of the value, or None while it waits.
    pub value: Option<Pin>,
}
/// Everything seen, tick by tick. Ticks that were not compared are empty.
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
impl<O: Operations<Value: Clone>, F: Fn() -> O> Panel<O, F> {
    /// Run one version and hand over every value that there was to see.
    pub(super) fn look(
        &self,
        version: &mut Version<'_>,
        mut each: impl FnMut(u64, Point, &O::Value),
    ) -> Result<Behaviour, Refusal<O::Error>> {
        let (graph, part) = (version.graph, version.part);
        let uses = part.boundary.outputs.iter();
        let mut points: Vec<(Point, Id, u32)> = uses
            .map(|e| (Point::Use(e.edge), e.target, e.port))
            .collect();
        let mut others = self.watched.clone();
        // Nothing depends on the region, so running it would show nothing.
        if (points.is_empty() && others.is_empty()) || self.observations.is_empty() {
            return Ok(Behaviour::default());
        }
        if self.scope == Scope::Graph {
            let all = graph.nodes()?.into_iter().map(|node| node.id);
            others.extend(all.filter(|id| !part.region.contains(id)));
        }
        if self.from > 0 && self.scope == Scope::Readers {
            // A delayed use can read a tick before the first one, which is not
            // among those compared here. Its reader shows what came of it.
            others.extend(part.boundary.outputs.iter().map(|e| e.owner));
        }
        points.extend(others.iter().map(|id| (Point::Occurrence(*id), *id, 0)));
        let options = Options {
            evaluation: Evaluation::OnDemand,
            ..self.options.clone()
        };
        let mut current = match self.from {
            0 => graph,
            _ => version.original,
        };
        let mut session = Session::new((self.operations)(), current, options)?;
        let mut seen = vec![];
        for (tick, values) in (0..).zip(&self.observations) {
            if tick == self.from && current.commit() != graph.commit() {
                current = graph;
                session.revise_from(current, tick, None)?;
            }
            let observed = session.observe(current, values.iter().cloned())?;
            let is_compared = tick >= self.from;
            let evaluated = match self.scope {
                Scope::Graph => session.settle(current)?,
                Scope::Readers if is_compared => {
                    session.demand(current, tick, points.iter().map(|p| p.1))?
                }
                Scope::Readers => Trace::default(),
            };
            if !is_compared {
                // So that a place in the list is still the number of a tick.
                seen.push(BTreeMap::new());
                continue;
            }
            version.effort.add(&observed);
            version.effort.add(&evaluated);
            let read = |&(point, id, port): &(Point, Id, u32)| {
                let value = match session.status(tick, id).ok_or(Error::Missing)? {
                    Status::Value(value) => {
                        each(tick, point, value);
                        Some(session.operations().identity(value))
                    }
                    Status::Pending(_) => None,
                };
                Ok((point, Seen { port, value }))
            };
            seen.push(points.iter().map(read).collect::<Result<_, Error>>()?);
        }
        Ok(Behaviour(seen))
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
        // No scope has this number, so nothing without them gives these bytes.
        if let Some(numerics) = ops.numerics() {
            w.byte(NUMERICS);
            w.raw(&numerics);
        }
        if self.from > 0 {
            w.byte(FROM);
            w.u64(self.from);
        }
        w.byte(match self.scope {
            Scope::Graph => 0,
            Scope::Readers => 1,
        });
        w.u64(self.needed);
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
    fn span(&self) -> Span {
        let ticks = self.observations.len() as u64;
        // Empty if the history ends before the first tick.
        Span {
            from: self.from,
            judged: self.from..ticks.max(self.from),
        }
    }
    fn rules(&self) -> Option<Rules> {
        Some(Rules::of(&(self.operations)()))
    }
    fn observe(&self, version: &mut Version<'_>) -> Result<Behaviour, Refusal<O::Error>> {
        self.look(version, |_, _, _| {})
    }
    fn judge(&self, original: &Behaviour, candidate: &Behaviour) -> Verdict {
        if original != candidate {
            return Verdict::Rejected;
        }
        match self.gap(original) {
            Some(gap) => Verdict::Insufficient(gap.to_string()),
            None => Verdict::Accepted,
        }
    }
    /// From the first compared tick on. What counts is there in full. Of the other results there is one digest
    /// for each tick, which shows that one differs and not which. Running the
    /// trial again does.
    fn encode(&self, evidence: &Behaviour) -> Vec<u8> {
        let mut w = Writer::new();
        for tick in evidence.0.iter().skip(self.from as usize) {
            let (counted, others): (Vec<_>, Vec<_>) =
                tick.iter().partition(|(point, _)| self.counts(point));
            w.u64(counted.len() as u64);
            write(&mut w, &counted);
            let mut rest = Writer::new();
            write(&mut rest, &others);
            w.u64(others.len() as u64);
            w.raw(&pin(&rest.finish()));
        }
        w.finish()
    }
}
fn write(w: &mut Writer, points: &[(&Point, &Seen)]) {
    for (point, seen) in points {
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
