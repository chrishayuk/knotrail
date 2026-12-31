//! Post-result shortlist sensitivity. Input excludes blind outcomes by construction.
use learn_invent_control::R;
use serde::Deserialize;
use std::io::{self, BufRead};
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Trial {
    pilot_delta: i64,
    effect: i64,
    calls: [i64; 3],
    harms: [i64; 3],
}
fn main() -> R<()> {
    for line in io::stdin().lock().lines() {
        let xs: Vec<Trial> = serde_json::from_str(&line?)?;
        let mut eligible: Vec<_> = (0..xs.len())
            .filter(|&i| xs[i].effect > 0 && xs[i].pilot_delta * 100000000 > 554247426 * 128)
            .collect();
        eligible.sort_by_key(|&i| -xs[i].pilot_delta);
        eligible.truncate(4);
        let ids = [0, 1, 2].map(|arm| {
            *eligible
                .iter()
                .min_by_key(|&&i| {
                    let t = &xs[i];
                    (
                        (t.harms[arm] + 1) * 1000000 / (t.calls[arm] + 2),
                        -t.pilot_delta,
                    )
                })
                .unwrap()
        });
        println!(
            "{}",
            serde_json::json!({"baseline":eligible[0],"pool":eligible,"challenged":ids})
        );
    }
    Ok(())
}
