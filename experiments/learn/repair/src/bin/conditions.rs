//! Opaque conjunction induction. No access to the environment or verifier.
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Input {
    width: usize,
    minimum: usize,
    rows: Vec<(Vec<usize>, bool)>,
}
#[derive(Default, Serialize)]
struct Layer {
    attempts: usize,
    blocks: usize,
    pure: usize,
    subsumed: usize,
    capped: bool,
}
#[derive(Serialize)]
struct Candidate {
    atoms: Vec<usize>,
    support: usize,
    witness: usize,
    probe: usize,
}
struct Search {
    columns: Vec<Vec<u64>>,
    bad: Vec<u64>,
    min: usize,
    short: BTreeSet<Vec<usize>>,
    stats: Layer,
    hits: Vec<Candidate>,
}
impl Search {
    fn visit(&mut self, prefix: &mut Vec<usize>, mask: &[u64], start: usize, remaining: usize) {
        let mut next = vec![0; mask.len()];
        for j in start..self.columns.len() + 1 - remaining {
            if self.stats.attempts >= 2_000_000 {
                self.stats.capped = true;
                return;
            }
            self.stats.attempts += 1;
            let mut support = 0;
            let mut failed = false;
            for (k, &m) in mask.iter().enumerate() {
                let x = m & self.columns[j][k];
                next[k] = x;
                support += x.count_ones() as usize;
                failed |= self.bad[k] & x != 0;
                if remaining == 1 && failed {
                    self.stats.blocks += k + 1;
                    break;
                }
            }
            if remaining == 1 && failed {
                continue;
            }
            self.stats.blocks += mask.len();
            if support < self.min {
                continue;
            }
            prefix.push(j);
            if remaining > 1 {
                self.visit(prefix, &next, j + 1, remaining - 1)
            } else {
                self.stats.pure += 1;
                if self
                    .short
                    .iter()
                    .any(|s| s.iter().all(|k| prefix.contains(k)))
                {
                    self.stats.subsumed += 1;
                } else {
                    let (k, v) = next.iter().enumerate().find(|(_, v)| **v != 0).unwrap();
                    self.hits.push(Candidate {
                        probe: self.stats.attempts,
                        atoms: prefix.clone(),
                        support,
                        witness: k * 64 + v.trailing_zeros() as usize,
                    });
                }
            }
            prefix.pop();
        }
    }
}
fn main() {
    let f: Input = serde_json::from_reader(std::io::stdin()).unwrap();
    assert!((4..=2048).contains(&f.width) && !f.rows.is_empty() && f.minimum > 0);
    let n = f.rows.len().div_ceil(64);
    let mut s = Search {
        columns: vec![vec![0; n]; f.width],
        bad: vec![0; n],
        min: f.minimum,
        short: BTreeSet::new(),
        stats: Layer::default(),
        hits: vec![],
    };
    for (i, (row, good)) in f.rows.iter().enumerate() {
        for &j in row {
            s.columns[j][i / 64] |= 1 << (i % 64)
        }
        if !good {
            s.bad[i / 64] |= 1 << (i % 64)
        }
    }
    let mut layers = vec![];
    let mut rules = vec![];
    for depth in 1..=4 {
        s.visit(&mut vec![], &vec![u64::MAX; n], 0, depth);
        s.hits
            .sort_by_key(|r| (std::cmp::Reverse(r.support), r.atoms.clone()));
        for v in &s.hits {
            s.short.insert(v.atoms.clone());
        }
        s.hits.truncate(128);
        rules.append(&mut s.hits);
        layers.push(std::mem::take(&mut s.stats));
    }
    println!("{}", serde_json::json!({"layers":layers,"rules":rules}));
}
