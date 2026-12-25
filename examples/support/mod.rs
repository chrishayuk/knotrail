//! Shared by the measurement examples.
use knotrail::snapshot::Pin;
use std::{fmt::Debug, time::Instant};

/// Any failure ends the measurement. Only its description is kept.
pub struct Abort(pub String);
impl<E: Debug> From<E> for Abort {
    fn from(e: E) -> Self {
        Self(format!("{e:?}"))
    }
}
pub type Outcome<T> = Result<T, Abort>;

/// Deterministic scattered IDs in 1..=n.
pub fn scatter(i: u64, n: u64) -> u64 {
    let x = i.wrapping_add(1).wrapping_mul(0x9e37_79b9_7f4a_7c15);
    (x ^ (x >> 29)).wrapping_mul(0xbf58_476d_1ce4_e5b9) % n + 1
}
pub fn report(phase: &str, start: Instant, times: u64) {
    let each = start.elapsed().as_secs_f64() * 1e3 / times as f64;
    println!("{phase}_ms={each:.4}");
}
#[allow(dead_code)]
pub fn percentiles(phase: &str, mut millis: Vec<f64>) {
    millis.sort_by(f64::total_cmp);
    let at = |q: f64| millis[((millis.len() - 1) as f64 * q) as usize];
    println!(
        "{phase}_ms p50={:.4} p99={:.4} max={:.4}",
        at(0.5),
        at(0.99),
        at(1.0)
    );
}
#[allow(dead_code)]
pub fn short(pin: Pin) -> String {
    pin[..6].iter().map(|b| format!("{b:02x}")).collect()
}
pub fn finish(outcome: Outcome<()>) {
    if let Err(Abort(reason)) = outcome {
        eprintln!("{reason}");
        std::process::exit(1);
    }
}
