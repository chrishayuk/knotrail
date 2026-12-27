//! A learner whose log is kept, and all there is to see of a session. Shared by
//! the tests of the log.
use crate::learning::{Blown, Toy, LEARNED};
use knotrail::{compute::*, ordered2::*, Pin};
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

/// Sources. The second one waits at every tick at which nothing is observed.
pub const PROMPT: u64 = 1;
pub const WAITS: u64 = 2;
const NEVER: u64 = u64::MAX;
const DECLARED: u64 = 9;

/// Learns like [`Toy`], waits, and can be made to panic after some calls.
pub struct Pupil {
    pub toy: Toy,
    pub left: AtomicU64,
    /// Added to every sum in place of an honest result, for a learner that is not
    /// deterministic.
    pub drift: AtomicU64,
    pub version: Pin,
    pub numerics: Option<Pin>,
}
impl std::fmt::Display for Blown {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("blown")
    }
}
impl Default for Pupil {
    fn default() -> Self {
        Self::new(0)
    }
}
impl Pupil {
    /// Uses depend on a value alone as these bits say.
    pub fn new(values: u64) -> Self {
        Self {
            toy: Toy {
                values,
                ..Toy::default()
            },
            left: AtomicU64::new(NEVER),
            drift: AtomicU64::new(0),
            version: [2; 32],
            numerics: Some([4; 32]),
        }
    }
    #[allow(dead_code)]
    /// Panic after so many more calls, or never with None.
    pub fn burn_after(&self, calls: Option<u64>) {
        self.left.store(calls.unwrap_or(NEVER), Relaxed);
    }
    fn burn(&self) -> &Toy {
        let left = self.left.load(Relaxed);
        assert!(left > 0, "burnt");
        if left != NEVER {
            self.left.store(left - 1, Relaxed);
        }
        &self.toy
    }
}
impl Operations for Pupil {
    type Value = f64;
    type Error = Blown;
    fn version(&self) -> Pin {
        self.version
    }
    fn numerics(&self) -> Option<Pin> {
        self.numerics
    }
    fn run(&self, call: Call<'_, f64>) -> Result<f64, Blown> {
        let drift = self.drift.load(Relaxed) as f64;
        Ok(self.burn().run(call)? + drift)
    }
    fn identity(&self, value: &f64) -> Pin {
        self.burn().identity(value)
    }
    fn delay(&self, edge: &Outgoing<'_>) -> u64 {
        self.burn().delay(edge)
    }
    fn waits(&self, call: &Call<'_, f64>) -> Result<Vec<Wait>, Blown> {
        let is_waiting = call.node.id == WAITS && call.observed.is_none();
        self.burn();
        Ok(is_waiting
            .then_some(Wait::Observation)
            .into_iter()
            .collect())
    }
    fn dependence(&self, edge: &Outgoing<'_>, target: &Occurrence<'_>) -> Dependence {
        self.burn().dependence(edge, target)
    }
}
impl Evolve for Pupil {
    fn is_editor(&self, node: &Occurrence<'_>) -> bool {
        self.burn().is_editor(node)
    }
    fn edits(&self, node: &Occurrence<'_>, value: &f64) -> Vec<Edit> {
        self.burn().edits(node, value)
    }
}
pub struct Bits;
impl Codec for Bits {
    type Value = f64;
    fn version(&self) -> Pin {
        [3; 32]
    }
    fn encode(&self, value: &f64) -> Vec<u8> {
        value.to_bits().to_le_bytes().to_vec()
    }
    fn decode(&self, bytes: &[u8]) -> Option<f64> {
        Some(f64::from_bits(u64::from_le_bytes(bytes.try_into().ok()?)))
    }
}
pub const LINEAGE: Pin = [7; 32];
#[derive(Debug, PartialEq)]
pub enum Stands {
    Value(u64),
    Waits(Vec<Wait>),
}
/// Tick, occurrence, status, cause and provenance.
type Found = (u64, u64, Option<Stands>, Option<Pin>, Option<Pin>);
/// Every commit, observation, status, cause and provenance.
#[derive(Debug, PartialEq)]
pub struct Seen {
    pub graphs: Vec<Pin>,
    pub tip: Pin,
    /// Tick, occurrence, bits and whether it counts.
    observed: Vec<(u64, u64, u64, bool)>,
    results: Vec<Found>,
}
#[allow(dead_code)]
impl Seen {
    /// Everything but provenance.
    pub fn causes(&self) -> impl Iterator<Item = (u64, u64, &Option<Stands>, Option<Pin>)> {
        let results = self.results.iter();
        results.map(|(tick, id, status, cause, _)| (*tick, *id, status, *cause))
    }
    /// Everything that this shows is shown there too, and nothing is different.
    pub fn assert_part_of(&self, whole: &Self, at: &dyn Fn() -> String) {
        let told = |seen: &Self| (seen.graphs.clone(), seen.tip, seen.observed.clone());
        assert_eq!(told(self), told(whole), "{}", at());
        let mut all = whole.results.iter();
        for found in &self.results {
            let right = all.find(|other| (other.0, other.1) == (found.0, found.1));
            assert_eq!(Some(found), right, "{}", at());
        }
    }
    pub fn pending(&self) -> usize {
        let pending = |found: &&Found| matches!(found.2, Some(Stands::Waits(_)));
        self.results.iter().filter(pending).count()
    }
}
pub fn seen<O: Operations<Value = f64>>(session: &Session<O>) -> Seen {
    let ids = || 0..=2 * LEARNED + DECLARED;
    let ticks = 0..session.ticks();
    let result = |(tick, id)| {
        let status = session.status(tick, id).map(|status| match status {
            Status::Value(value) => Stands::Value(value.to_bits()),
            Status::Pending(waits) => Stands::Waits(waits.to_vec()),
        });
        let (cause, provenance) = (session.cause(tick, id), session.provenance(tick, id));
        (tick, id, status, cause, provenance)
    };
    let places = ticks
        .clone()
        .flat_map(|tick| ids().map(move |id| (tick, id)));
    let results = places.map(result).filter(|result| result.2.is_some());
    let observed = ids().flat_map(|id| {
        let all = session.observed(id);
        all.map(move |o| (o.tick, id, o.value.to_bits(), o.counts))
    });
    Seen {
        graphs: ticks.map(|t| session.revision_at(t).unwrap()).collect(),
        tip: session.revision(),
        observed: observed.collect(),
        results: results.collect(),
    }
}
