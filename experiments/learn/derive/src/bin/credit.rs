//! Research-only sensitivity analysis of a frozen grant schedule.
//! Input is reduced calibration data per selected projection, no evaluation labels.
use serde::Deserialize;
use serde_json::json;
use std::{
    collections::BTreeSet,
    io::{self, BufRead},
};
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Item {
    event: String,
    offer: String,
    expected: f64,
    groups: Vec<(usize, f64)>,
}
fn analyze(items: Vec<Item>) -> Result<serde_json::Value, &'static str> {
    let mut stats = vec![];
    let mut seen = BTreeSet::new();
    for r in &items {
        if !seen.insert(&r.event)
            || r.groups.is_empty()
            || r.groups.iter().any(|(n, v)| *n == 0 || !v.is_finite())
        {
            return Err("invalid or repeated grant");
        }
        let g = r.groups.len();
        let n = r.groups.iter().map(|x| x.0 as f64).sum::<f64>();
        let sum = r.groups.iter().map(|x| x.1).sum::<f64>();
        let mean = sum / n;
        if !(mean > 0. && (mean - r.expected).abs() < 1e-9) {
            return Err("estimate mismatch");
        }
        let se = (g > 1).then(|| {
            (r.groups
                .iter()
                .map(|(m, x)| (x - mean * *m as f64).powi(2))
                .sum::<f64>()
                * g as f64
                / (g - 1) as f64)
                .sqrt()
                / n
        });
        let worst = (g > 1).then(|| {
            r.groups
                .iter()
                .map(|(m, s)| (sum - s) / (n - *m as f64))
                .fold(f64::INFINITY, f64::min)
        });
        let conservative = se.map(|x| mean - 1.96 * x);
        stats.push(
            json!({"event":r.event,"offer":r.offer,"origins":g,"n":n,"estimated":mean,"se":se,
       "worst":worst,"lower":conservative,"stable":worst.is_some_and(|v|v>1e-12),
       "guard":conservative.is_some_and(|v|v>1e-12)}),
        );
    }
    // Deterministic priority only for matched spending, never the order of evaluation outcomes.
    let mut order: Vec<_> = (0..stats.len()).collect();
    order.sort_by(|&i, &j| items[j].expected.total_cmp(&items[i].expected));
    for (rank, i) in order.into_iter().enumerate() {
        stats[i]["rank"] = json!(rank)
    }
    Ok(json!({"ok":true,"grants":stats}))
}
fn main() -> Result<(), Box<dyn std::error::Error>> {
    for line in io::stdin().lock().lines() {
        let r = serde_json::from_str(&line?)
            .map_err(|_| "invalid input")
            .and_then(analyze);
        println!("{}", r.unwrap_or_else(|e| json!({"ok":false,"error":e})));
    }
    Ok(())
}
