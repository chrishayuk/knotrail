//! Running a graph from nothing and comparing results bit for bit.
use crate::{ops::Wider, program::options};
use knotrail::{
    compute::{Refusal, Session},
    ordered2::Graph,
    snapshot::Id,
};
use knotrail_qualify::Meter;
use std::{
    collections::{BTreeMap, BTreeSet},
    error::Error,
    fmt,
    time::{Duration, Instant},
};

pub type Outcome<T> = Result<T, Box<dyn Error>>;
/// What is supplied at one tick: a row for each token.
pub type Tick = Vec<(Id, Vec<f32>)>;
/// The result of every occurrence that has one, tick by tick.
pub type Results = Vec<BTreeMap<Id, Vec<f32>>>;

/// What something took. Time and memory are indications only.
#[derive(Clone, Copy, Debug, Default)]
pub struct Count {
    /// Operations looked at.
    pub examined: u64,
    /// Operations that ran.
    pub ran: u64,
    pub time: Duration,
    /// The most bytes in use at once on top of those before.
    pub peak: usize,
}
impl fmt::Display for Count {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (ms, kb) = (self.time.as_secs_f64() * 1e3, self.peak / 1000);
        let Self { examined, ran, .. } = self;
        write!(
            f,
            "examined {examined}, ran {ran}, {ms:.1} ms, peak {kb} KB"
        )
    }
}
impl Count {
    fn plus(self, more: Self) -> Self {
        Self {
            examined: self.examined + more.examined,
            ran: self.ran + more.ran,
            time: self.time + more.time,
            peak: self.peak.max(more.peak),
        }
    }
}
type Refused = Refusal<String>;

/// One call to a session and what it took.
pub fn counted<T>(
    session: &mut Session<Wider>,
    call: impl FnOnce(&mut Session<Wider>) -> Result<T, Refused>,
) -> Result<Count, Refused> {
    let start = Instant::now();
    let (done, peak) = Meter::peak(|| call(session));
    let time = start.elapsed();
    done?;
    let spent = session.spent();
    Ok(Count {
        examined: spent.logical.operations,
        ran: spent.physical.operations,
        time,
        peak,
    })
}
/// Every result that a session holds.
pub fn held(session: &Session<Wider>, graph: &Graph<'_>) -> Outcome<Results> {
    let nodes = graph.nodes()?;
    let at = |tick| {
        let rows = nodes.iter().filter_map(|node| {
            let row = session.value(tick, node.id)?;
            Some((node.id, row.clone()))
        });
        rows.collect()
    };
    Ok((0..session.ticks()).map(at).collect())
}
/// A new session that is given every tick, with nothing to start from.
pub fn cold(ops: &Wider, graph: &Graph<'_>, ticks: &[Tick]) -> Outcome<(Results, Count)> {
    let start = Instant::now();
    let mut all = Count::default();
    let (session, peak) = Meter::peak(|| -> Result<_, Refused> {
        let mut session = Session::new(ops.clone(), graph, options())?;
        for tick in ticks {
            let values = tick.iter().cloned();
            all = all.plus(counted(&mut session, |s| s.observe(graph, values))?);
        }
        Ok(session)
    });
    let count = Count {
        time: start.elapsed(),
        peak,
        ..all
    };
    Ok((held(&session?, graph)?, count))
}
/// How many rows two runs both have outside some occurrences, and the first
/// tick and occurrence at which they differ in any bit, or only one has a row.
pub fn compare(a: &Results, b: &Results, skip: &BTreeSet<Id>) -> (usize, Option<(usize, Id)>) {
    let nothing = BTreeMap::new();
    let mut compared = 0;
    for tick in 0..a.len().max(b.len()) {
        let [a, b] = [a, b].map(|side| side.get(tick).unwrap_or(&nothing));
        let ids: BTreeSet<Id> = a.keys().chain(b.keys()).copied().collect();
        for id in ids.difference(skip) {
            let bits = |side: &BTreeMap<Id, Vec<f32>>| {
                let row = side.get(id)?;
                Some(row.iter().map(|n| n.to_bits()).collect::<Vec<_>>())
            };
            if bits(a).is_none() || bits(a) != bits(b) {
                return (compared, Some((tick, *id)));
            }
            compared += 1;
        }
    }
    (compared, None)
}
