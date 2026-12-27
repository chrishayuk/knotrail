//! What the sensors read and what turned out to be true, tick by tick. It
//! stands in for the world, so the learner and its reference both get it.

/// The sensors that something is observed at. All others stay silent.
pub const NAMES: [&str; 8] = [
    "sun", "wind", "rain", "tide", "dust", "noise", "heat", "snow",
];
const STEPS: u64 = 1024;
/// From this tick on the tide matters too.
const TIDE_COMES: u64 = 60;
/// After so many ticks the sun counts the other way.
const SEASON: u64 = 150;

fn mix(n: u64) -> u64 {
    let x = n.wrapping_add(1).wrapping_mul(0x9e37_79b9_7f4a_7c15);
    let x = (x ^ (x >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    let x = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    x ^ (x >> 31)
}
/// From -1 to 1 in steps that binary64 has exactly.
fn spread(n: u64) -> f64 {
    let step = mix(n) % (2 * STEPS + 1);
    (step as f64 - STEPS as f64) / STEPS as f64
}
/// One reading for each of [`NAMES`].
pub fn readings(tick: u64) -> [f64; NAMES.len()] {
    let first = tick * (NAMES.len() as u64 + 1);
    std::array::from_fn(|k| spread(first + k as u64))
}
/// What the learner should have predicted. A little of it is noise.
pub fn truth(tick: u64) -> f64 {
    let [sun, wind, _, tide, ..] = readings(tick);
    let sun_counts = match (tick / SEASON).is_multiple_of(2) {
        true => 2.0,
        false => -1.0,
    };
    let tide_counts = if tick < TIDE_COMES { 0.0 } else { 3.0 };
    let noise = spread(tick * (NAMES.len() as u64 + 1) + NAMES.len() as u64) / 32.0;
    sun_counts * sun - 1.5 * wind + tide_counts * tide + noise
}
