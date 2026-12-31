//! Same 82 worlds as inquiry/economics.py. Unit cost, binary probes only.
use super::*;
use learn_derive::ProbeIndex;
use std::hint::black_box;
use std::time::Instant;
fn median(mut f: impl FnMut()) -> u128 {
    let mut samples = vec![];
    for _ in 0..9 {
        let t = Instant::now();
        f();
        samples.push(t.elapsed().as_micros());
    }
    samples.sort();
    samples[4]
}
#[test]
fn decomposition() {
    let mut rows = vec![];
    for a in 0..6 {
        for b in a + 1..6 {
            for law in 0..16 {
                let row = (0..64)
                    .map(|x| (law >> (2 * ((x >> (5 - a)) & 1) + ((x >> (5 - b)) & 1))) & 1)
                    .collect::<Vec<i64>>();
                if !rows.contains(&row) {
                    rows.push(row);
                }
            }
        }
    }
    assert_eq!(rows.len(), 164);
    let mut p = Panel {
        costs: vec![1; 64],
        rows,
        observations: vec![],
        budget: 32,
    };
    let index = ProbeIndex::new(&p.rows, &p.costs).unwrap();
    let mut inputs = vec![];
    let mut answers = vec![];
    let mut paths = vec![];
    for truth in p.rows.iter().filter(|r| r[0] == 0) {
        p.observations = vec![(0, 0)];
        p.budget = 32;
        let mut live = index.start();

        live.observe(0, 0).unwrap();
        let mut path = vec![];
        loop {
            let value = p.assess(&vec![true; p.observations.len()]).unwrap();
            let next = live.choose(32);
            assert_eq!(value["next"], json!(next));
            inputs.push(serde_json::to_vec(&json!({"rows":p.rows,"costs":p.costs,"budget":p.budget,"observations":p.observations})).unwrap());
            answers.push(value);
            let Some(q) = next else { break };
            path.push(q);
            p.observations.push((q, truth[q]));
            p.budget -= 1;
            live.observe(q, truth[q]).unwrap();
        }
        paths.push(path);
    }
    let cases: Vec<Panel> = inputs
        .iter()
        .map(|v| serde_json::from_slice(v).unwrap())
        .collect();
    assert_eq!(paths.len(), 82);
    assert_eq!(cases.len(), 610);
    let decode = median(|| {
        for v in &inputs {
            black_box(serde_json::from_slice::<Panel>(v).unwrap());
        }
    });
    let assess = median(|| {
        for panel in &cases {
            black_box(panel.assess(&vec![true; panel.observations.len()]).unwrap());
        }
    });
    let encode = median(|| {
        for v in &answers {
            black_box(serde_json::to_vec(v).unwrap());
        }
    });
    let setup = median(|| {
        black_box(ProbeIndex::new(&p.rows, &p.costs).unwrap());
    });
    let indexed = median(|| {
        for truth in p.rows.iter().filter(|r| r[0] == 0) {
            let mut live = index.start();

            live.observe(0, 0).unwrap();
            while let Some(q) = black_box(live.choose(32)) {
                live.observe(q, truth[q]).unwrap();
            }
        }
    });
    println!(
        "{}",
        json!({"unit":"us","repetitions":9,"worlds":82,"next_checked":cases.len(),"decode":decode,"assess_and_receipt":assess,"encode":encode,"index_build":setup,"indexed_next_and_update":indexed})
    );
}
#[test]
fn mixed_prices() {
    let mut seed = 8123u64;
    let mut draw = || {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
        seed >> 32
    };
    for n in [1, 2, 63, 64, 65, 128, 164, 512] {
        for round in 0..20 {
            let mut p = Panel {
                rows: (0..n)
                    .map(|_| (0..29).map(|j| (draw() % (1 + j % 6)) as i64).collect())
                    .collect(),
                costs: (0..29).map(|_| (draw() % 9) as u32).collect(),
                observations: vec![],
                budget: round,
            };
            let idx = ProbeIndex::new(&p.rows, &p.costs).unwrap();
            let mut live = idx.start();
            loop {
                let r = p.assess(&vec![true; p.observations.len()]).unwrap();
                let q = live.choose(p.budget);
                assert_eq!(r["next"], json!(q));
                assert_eq!(r["survivors"].as_array().unwrap().len(), live.survivors());
                let Some(q) = q else { break };
                let y = p.rows[0][q];
                live.observe(q, y).unwrap();
                p.observations.push((q, y));
                p.budget -= p.costs[q];
            }
            live.observe(0, -1).unwrap();
            assert_eq!(live.survivors(), 0);
            assert!(live.observe(30, 1).is_err());
        }
    }
}
