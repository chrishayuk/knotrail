//! What was observed and replaced, and learning all of it from nothing.
use crate::{
    learning::{base, build, Blown, Toy, LIMITS},
    random::Random,
};
use knotrail::{compute::*, ordered2::*, snapshot::Pin};
use std::collections::BTreeMap;

pub const NOBODY: u64 = 0;
pub const NODES: u64 = 8;

impl Toy {
    pub fn new(values: u64) -> Self {
        Self {
            values,
            ..Self::default()
        }
    }
}
#[derive(Clone, Default)]
pub struct History {
    pub observations: Vec<Vec<(u64, f64)>>,
    pub replaced: BTreeMap<(u64, u64), f64>,
}
pub type Refused = Refusal<Blown>;
/// Learn everything from the first commit in a store that holds nothing else.
pub fn cold(
    store: &Store<'_>,
    base: Pin,
    history: &History,
    values: u64,
) -> Result<Evolution<Toy>, Refused> {
    let packed = compact(store, &[base], 1 << 20).unwrap();
    let mut fresh = Store::new();
    fresh
        .attach(packed.bytes(), packed.pin(), Verify::Now)
        .unwrap();
    let mut e = Evolution::new(Toy::new(values), &Graph::open(&fresh, base)?, LIMITS)?;
    for (tick, values) in (0..).zip(&history.observations) {
        e.observe(&mut fresh, values.iter().copied())?;
        for ((_, id), v) in history.replaced.range((tick, 0)..(tick + 1, 0)) {
            e.intervene(&mut fresh, tick, *id, Some(*v))?;
        }
    }
    Ok(e)
}
/// Which uses depend on a value alone. Every fourth history has none and every
/// fourth only such uses. The others mix them.
pub fn mix(seed: u64) -> u64 {
    match seed % 4 {
        0 => 0,
        1 => u64::MAX,
        _ => seed.wrapping_mul(0x9E37_79B9_7F4A_7C15),
    }
}
impl Random {
    pub fn next(&mut self, n: u64) -> u64 {
        self.draw() % n
    }
    pub fn number(&mut self) -> f64 {
        self.next(24) as f64 / 8.0
    }
}
pub fn start(store: &mut Store<'_>) -> (Pin, Evolution<Toy>) {
    let first = build(store, &[], &base(0.0));
    let e = Evolution::new(Toy::default(), &Graph::open(store, first).unwrap(), LIMITS).unwrap();
    (first, e)
}
