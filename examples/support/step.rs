//! What one step of a measurement costs.
use super::{counting, instructions, support::Outcome};
use knotrail::compute::Spent;
use std::time::Instant;

/// Work of one step, the most memory it had at once, and what is held after it. Both
/// are beyond what the graph takes, which is `ground`.
pub fn measured<T>(
    ground: usize,
    step: &str,
    run: impl FnOnce() -> Outcome<(T, Spent)>,
) -> Outcome<T> {
    counting::take_peak();
    let before = instructions::so_far();
    let start = Instant::now();
    let (done, spent) = run()?;
    let ms = start.elapsed().as_secs_f64() * 1e3;
    let count = instructions::so_far().zip(before);
    let millions = count.map_or("?".into(), |(now, then)| {
        ((now - then) / 1_000_000).to_string()
    });
    let [peak, kept] =
        [counting::take_peak(), counting::live()].map(|bytes| bytes.saturating_sub(ground) / 1000);
    let (own, again) = (spent.logical.operations, spent.restoring.operations);
    println!(
        "  {step}: own={own} again={again} minstr={millions} ms={ms:.1} peak_kb={peak} kept_kb={kept}"
    );
    Ok(done)
}
