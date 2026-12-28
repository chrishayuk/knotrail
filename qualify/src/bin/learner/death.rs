//! A process that kills itself at a chosen point inside a save, so that a test
//! does not depend on hitting it from outside.
use std::{
    process::{self, Command},
    sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed},
};

/// Values left until the process dies, or zero if it never does.
static LEFT: AtomicU64 = AtomicU64::new(0);
static IS_SAVING: AtomicBool = AtomicBool::new(false);

/// Nothing can go on after this, no destructor runs and no buffer is flushed.
fn die() -> ! {
    let own = process::id().to_string();
    // The standard library cannot send SIGKILL to its own process.
    let _ = Command::new("kill").args(["-9", &own]).status();
    process::abort()
}
/// A value of the evidence or a result is about to be written. Values are also
/// encoded to tell them apart, which is no writing.
pub fn encoding() {
    if !IS_SAVING.load(Relaxed) {
        return;
    }
    let left = LEFT.load(Relaxed);
    LEFT.store(left.saturating_sub(1), Relaxed);
    if left == 1 {
        die();
    }
}
pub fn while_saving<T>(save: impl FnOnce() -> T) -> T {
    IS_SAVING.store(true, Relaxed);
    let saved = save();
    IS_SAVING.store(false, Relaxed);
    saved
}
/// Die at the value with this number, counted from one.
pub fn choose(number: u64) {
    LEFT.store(number, Relaxed);
}
