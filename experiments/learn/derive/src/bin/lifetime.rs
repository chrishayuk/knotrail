//! Price a single replacement opportunity in independent synthetic lifetimes.
//! Counts come from complete native replay. Model fitting sees only prior worlds.
use knotrail_learn::qualify;
use serde::Deserialize;
use serde_json::{json, Value as J};
use std::collections::BTreeMap;

#[derive(Deserialize)]
struct Costs {
    common: i64,
    plan: i64,
    blocks: BTreeMap<String, [i64; 2]>,
}
#[derive(Clone, Copy)]
struct History {
    previous: i64,
    last: i64,
}
struct Episode {
    past: History,
    next: i64,
    kind: &'static str,
}
fn random(seed: &mut u64, n: u64) -> i64 {
    *seed = seed
        .wrapping_mul(6364136223846793005)
        .wrapping_add(1442695040888963407);
    ((*seed >> 32) % n) as i64
}
fn worlds(seed: u64, n: usize, law: usize) -> Vec<Episode> {
    let mut s = seed;
    (0..n)
        .map(|_| {
            let last = 100 + random(&mut s, 4801);
            let previous = (last + random(&mut s, 3201) - 1600).clamp(100, 4900);
            let noise = random(&mut s, 1201) - 600;
            let trend = last - previous;
            let next = match law {
                0 | 3 => last + trend + noise,
                1 => last - trend + noise,
                _ => 100 + random(&mut s, 4801),
            }
            .clamp(0, 8000);
            let kind = if law != 3 {
                "same"
            } else {
                ["sibling", "small", "child"][random(&mut s, 3) as usize]
            };
            Episode {
                past: History { previous, last },
                next,
                kind,
            }
        })
        .collect()
}
fn bucket(h: History) -> usize {
    (h.last / 1000 * 3 + 1 + (h.last - h.previous).signum()) as usize
}
#[derive(Default)]
struct Forecast {
    stats: [(i64, i64); 15],
}
impl Forecast {
    fn fit(rows: &[Episode]) -> Self {
        let mut f = Self::default();
        for row in rows {
            let a = &mut f.stats[bucket(row.past)];
            a.0 += row.next;
            a.1 += 1;
        }
        f
    }
    fn predict(&self, h: History) -> i64 {
        let (s, n) = self.stats[bucket(h)];
        if n > 0 {
            s / n
        } else {
            h.last
        }
    }
}
fn decide(policy: &str, h: History, f: &Forecast, price: i64, save: i64) -> bool {
    match policy {
        "never" => false,
        "always" => true,
        "frequency" => h.previous + h.last >= 4096,
        "persist" => h.last * save > price,
        "trend" => (2 * h.last - h.previous).max(0) * save > price,
        "fitted" => f.predict(h) * save > price,
        _ => unreachable!(),
    }
}
fn evaluate(c: &Costs, rows: &[Episode], f: &Forecast, policy: &str) -> J {
    let [old, new] = c.blocks["same"];
    let mut prior = 0;
    let mut upkeep = 0;
    let mut future = 0;
    let mut adopted = 0;
    let mut missed = 0;
    let mut abs = 0;
    let mut control = vec![];
    let mut choices = vec![];
    for (i, row) in rows.iter().enumerate() {
        let [a, b] = c.blocks[row.kind];
        let net = (a - b) * row.next - c.plan;
        let switch = if policy == "oracle" {
            net > 0
        } else {
            decide(policy, row.past, f, c.plan, old - new)
        };
        let v = if switch { b } else { a };
        prior += (row.past.previous + row.past.last) * old;
        if switch {
            upkeep += c.plan;
            adopted += 1
        } else if net > 0 {
            missed += 1
        }
        future += row.next * v;
        control.push((i.to_string(), Some(-a * row.next)));
        choices.push((
            i.to_string(),
            Some(-v * row.next - if switch { c.plan } else { 0 }),
        ));
        if matches!(policy, "persist" | "fitted" | "trend") {
            let forecast = match policy {
                "fitted" => f.predict(row.past),
                "trend" => (2 * row.past.last - row.past.previous).max(0),
                _ => row.past.last,
            };
            abs += (forecast - row.next).abs();
        }
    }
    let paired = qualify(&control, &choices).unwrap();
    let common = c.common * rows.len() as i64;
    json!({"policy":policy,"n":rows.len(),"adopt":adopted,"missed":missed,"acquisition_and_checks":common,"past_execution":prior,"maintenance":upkeep,"future_execution":future,"total":common+prior+upkeep+future,"versus_never":paired,"absolute_error":matches!(policy,"persist"|"trend"|"fitted").then_some(abs)})
}
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let c: Costs = serde_json::from_reader(std::io::stdin())?;
    let dev = worlds(1001, 96, 0);
    let f = Forecast::fit(&dev);
    let mut panels = vec![];
    for (law, name) in ["continued", "reversed", "independent", "workload_change"]
        .iter()
        .enumerate()
    {
        let rows = worlds(2002 + law as u64, 128, law);
        let policies: Vec<_> = [
            "never",
            "always",
            "frequency",
            "persist",
            "trend",
            "fitted",
            "oracle",
        ]
        .iter()
        .map(|p| evaluate(&c, &rows, &f, p))
        .collect();
        panels.push(json!({"panel":name,"policies":policies}));
    }
    let teaching = evaluate(&c, &dev, &f, "never");
    println!(
        "{}",
        serde_json::to_string_pretty(
            &json!({"teaching":teaching,"stats":f.stats,"panels":panels})
        )?
    );
    Ok(())
}
#[test]
fn budget_and_scope() {
    let f = Forecast::default();
    let h = History {
        previous: 4,
        last: 4,
    };
    assert!(!decide("persist", h, &f, 8, 2));
    assert!(decide("persist", h, &f, 7, 2));
    assert_eq!(f.predict(h), 4);
    for (x, y) in [(0, 0), (4900, 0), (100, 4900)] {
        assert!(
            bucket(History {
                previous: y,
                last: x
            }) < 15
        )
    }
}
