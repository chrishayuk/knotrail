//! A process that kills itself at a chosen point inside a save, so that a test
//! does not depend on hitting it from outside.
use knotrail_qualify::Outcome;
use std::{
    process::{self, Command},
    sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed},
};

/// Passed a number of times. The process dies the time that `left` counts down
/// to, and never if that is zero.
pub struct Point {
    left: AtomicU64,
}
impl Point {
    const fn never() -> Self {
        let left = AtomicU64::new(0);
        Self { left }
    }
    pub fn pass(&self) {
        let left = self.left.load(Relaxed);
        self.left.store(left.saturating_sub(1), Relaxed);
        if left == 1 {
            die();
        }
    }
}
/// A value of the evidence or a result is about to be written.
static VALUE: Point = Point::never();
/// A graph was published.
pub static GRAPH: Point = Point::never();
static IS_SAVING: AtomicBool = AtomicBool::new(false);

/// Nothing can go on after this, no destructor runs and no buffer is flushed.
fn die() -> ! {
    let own = process::id().to_string();
    // The standard library cannot send SIGKILL to its own process.
    let _ = Command::new("kill").args(["-9", &own]).status();
    process::abort()
}
/// Values are also encoded to tell them apart, which is no writing.
pub fn encoding() {
    if IS_SAVING.load(Relaxed) {
        VALUE.pass();
    }
}
pub fn while_saving<T>(save: impl FnOnce() -> T) -> T {
    IS_SAVING.store(true, Relaxed);
    let saved = save();
    IS_SAVING.store(false, Relaxed);
    saved
}
/// Die at the value or graph with this number, counted from one.
pub fn choose(point: &str, number: u64) -> Outcome<()> {
    let point = match point {
        "value" => &VALUE,
        "graph" => &GRAPH,
        _ => return Err("die at a value or a graph".into()),
    };
    point.left.store(number, Relaxed);
    Ok(())
}
