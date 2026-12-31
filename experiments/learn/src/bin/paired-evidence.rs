//! Offline, optional research intake. No consumer models or policies.
use knotrail_learn::qualify_scores;
use serde_json::json;
use std::{collections::BTreeMap, io};
type Rows = Vec<(String, Option<f64>, Option<f64>)>;
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let input: BTreeMap<String, Rows> = serde_json::from_reader(io::stdin().lock())?;
    let mut reports = BTreeMap::new();
    for (population, rows) in input {
        let left: Vec<_> = rows.iter().map(|(id, x, _)| (id.clone(), *x)).collect();
        let mut right: Vec<_> = rows.iter().map(|(id, _, y)| (id.clone(), *y)).collect();
        let matched = qualify_scores(&left, &right)?;
        if right.len() < 2 {
            return Err("need two rows to test order".into());
        }
        right.swap(0, 1);
        if qualify_scores(&left, &right).is_ok() {
            return Err("permuted ids accepted".into());
        }
        reports.insert(
            population,
            json!({"matched":matched,"permutation_refused":true}),
        );
    }
    println!("{}", serde_json::to_string_pretty(&reports)?);
    Ok(())
}
