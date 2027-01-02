//! Read native Foundation checkpoints and compare consumer-emitted score receipts.
use knotrail::ordered2::{Durability, Repository, Verify};
use knotrail_learn::{qualify, qualify_scores, replay};
use serde_json::{json, Value};
use std::{collections::BTreeMap, fs, path::Path};

type Position = (usize, usize, usize, [f64; 4]);
struct Panel {
    bits: Vec<(String, Option<f64>)>,
    wins: Vec<(String, Option<i64>)>,
    correct: usize,
}

fn read(path: &Path) -> Value {
    serde_json::from_slice(&fs::read(path).unwrap()).unwrap()
}
fn load(d: &Path, key: &str, expected: &str) -> Panel {
    let meta = read(&d.join(format!("{key}.json")));
    let bytes = fs::read(d.join(format!("{key}.rows"))).unwrap();
    let digest: String = knotrail::pin(&bytes)
        .iter()
        .map(|v| format!("{v:02x}"))
        .collect();
    assert_eq!(meta["position_digest"], digest);
    assert_eq!(meta["pin"], expected);
    let stories: Vec<Vec<Position>> = serde_json::from_slice(&bytes).unwrap();
    let mut p = Panel {
        bits: vec![],
        wins: vec![],
        correct: 0,
    };
    let mut cost = 0.;
    for (story, rows) in stories.iter().enumerate() {
        for &(line, slot, bucket, [bits, win, ..]) in rows {
            let id = format!("{story}/{line}/{slot}/{bucket}");
            cost += bits;
            p.bits.push((id.clone(), Some(-bits)));
            p.wins.push((id, Some(i64::from(win == 1.))));
            p.correct += usize::from(win == 1.);
        }
    }
    assert_eq!(meta["targets"], p.bits.len());
    assert!(
        (2f64.powf(cost / p.bits.len() as f64) - meta["perplexity"].as_f64().unwrap()).abs() < 1e-9
    );
    p
}

fn main() {
    let jobs: Value = serde_json::from_reader(std::io::stdin()).unwrap();
    let mut panels = BTreeMap::new();
    for (arm, model) in jobs["models"].as_object().unwrap() {
        let repo =
            Repository::open(Path::new(model.as_str().unwrap()), Durability::System).unwrap();
        let store = repo.load(Verify::Now).unwrap();
        for (name, item) in jobs["panels"].as_object().unwrap() {
            if item["model"] != *arm {
                continue;
            }
            let expected = item["pin"].as_str().unwrap();
            let graph = replay::reopen(&store, expected).unwrap();
            assert_eq!(graph.get(1).unwrap().record.label, "Foundation");
            if item["size"] == 10000 {
                assert_eq!(Some(graph.commit()), repo.head("foundation").unwrap());
            }
            let p = load(
                Path::new(item["dir"].as_str().unwrap()),
                item["key"].as_str().unwrap(),
                expected,
            );
            panels.insert(name.as_str(), p);
        }
    }
    for pair in jobs["pairs"].as_array().unwrap() {
        let a = &panels[pair[0].as_str().unwrap()];
        let b = &panels[pair[1].as_str().unwrap()];
        let m = qualify_scores(&a.bits, &b.bits).unwrap();
        let w = qualify(&a.wins, &b.wins).unwrap();
        println!(
            "{}",
            json!({"pair":pair,"retained":a.correct-w.degraded,"gained":w.improved,"lost":w.degraded,
            "improved":m.improved,"degraded":m.degraded,"same":m.equal,"gross_gain":m.gross_gain,"gross_loss":m.gross_loss,"net_bits":m.net})
        );
    }
}
