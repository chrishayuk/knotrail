//! Cost attribution for the generated world. Times are never correctness gates.
use super::{
    constrain, discovery::Search, hex, json, learn, lesson, node, read, Json, Result, ALL, WIDTH,
};
use knotrail::ordered2::{commit, load, Durability, Edit, Repository, Store, Verify};
use knotrail_learn::{compare, qualify, qualify_scores, replay, Plan, Subject, Trace};
use std::{fs, hint::black_box, path::Path, time::Instant};

fn timed<T>(f: impl FnOnce() -> T) -> (T, u128) {
    let start = Instant::now();
    let result = black_box(f());
    (result, start.elapsed().as_nanos())
}

// Repeat the same adapter calls without Learn's coordination and trace checks.
fn direct(search: &Search, p: &Plan, omit: bool) -> Trace {
    let mut r = search.reopen(p).unwrap();
    let initial = search.inspect(&mut r).unwrap();
    if omit {
        search.withhold(&mut r, &p.target).unwrap();
    }
    let ready = search.inspect(&mut r).unwrap();
    let steps = p
        .lessons
        .iter()
        .map(|l| search.advance(&mut r, l).unwrap())
        .collect();
    let end = search.inspect(&mut r).unwrap();
    Trace {
        initial,
        ready,
        steps,
        end,
    }
}

fn comparisons(n: usize) -> Json {
    let mut totals = [0u128; 4];
    // Bounded batches keep plan construction outside all four intervals. Rotate
    // the order to reduce warm-cache bias between direct and coordinated runs.
    for start in (0..n).step_by(256) {
        let trials: Vec<_> = (start..(start + 256).min(n))
            .map(|i| {
                let s = Search::new(167 + i as u64, 1, i % 2 == 0, i % 4 >= 2);
                let plan = s.plan();
                (s, plan)
            })
            .collect();
        for (s, p) in trials.iter().take(4) {
            let checked = compare(s, p).unwrap();
            assert_eq!(checked.control, direct(s, p, false));
            assert_eq!(checked.withheld, direct(s, p, true));
        }
        let mut ready: Vec<_> = trials.iter().map(|(s, p)| s.reopen(p).unwrap()).collect();
        totals[0] += timed(|| {
            for ((s, p), r) in trials.iter().zip(&mut ready) {
                black_box(s.withhold(r, &p.target).unwrap());
            }
        })
        .1;
        let mut order = [1, 2, 3];
        order.rotate_left((start / 256) % 3);
        for k in order {
            totals[k] += timed(|| {
                for (s, p) in &trials {
                    if k == 3 {
                        black_box(compare(s, p).unwrap());
                    } else {
                        for i in 0..(k * 2) {
                            black_box(direct(s, p, i % 2 == 1));
                        }
                    }
                }
            })
            .1;
        }
    }
    json!({"opportunities":n,"withhold_ns":totals[0],"two_direct_sessions_ns":totals[1],
        "four_direct_sessions_ns":totals[2],"compare_ns":totals[3]})
}

fn accounting(n: usize) -> Json {
    let a: Vec<_> = (0..n)
        .map(|i| (i.to_string(), Some(i64::from(i % 3 == 0))))
        .collect();
    let b: Vec<_> = (0..n)
        .map(|i| (i.to_string(), Some(i64::from(i % 2 == 0))))
        .collect();
    let (m, int_ns) = timed(|| qualify(&a, &b).unwrap());
    let real = |xs: super::Cases| {
        xs.into_iter()
            .map(|(id, x)| (id, x.map(|v| v as f64)))
            .collect::<Vec<_>>()
    };
    let (x, y) = (real(a), real(b));
    let (f, real_ns) = timed(|| qualify_scores(&x, &y).unwrap());
    assert_eq!(
        (m.improved, m.degraded, m.equal),
        (f.improved, f.degraded, f.equal)
    );
    assert_eq!(m.scored_pairs, n);
    assert_eq!(m.net, n.div_ceil(2) as i128 - n.div_ceil(3) as i128);
    json!({"integer_ns":int_ns,"float_ns":real_ns,"matched":m})
}

fn bytes(dir: &Path) -> Result<u64> {
    let mut total = 0;
    for entry in fs::read_dir(dir)? {
        let path = entry?.path();
        total += if path.is_dir() {
            bytes(&path)?
        } else {
            path.metadata()?.len()
        };
    }
    Ok(total)
}

// Learn one more rule from the reopened parent's last acquired selector.
fn continue_from(
    store: &Store<'_>,
    parent: knotrail::Pin,
    count: u64,
) -> knotrail::ordered2::Commit {
    let graph = replay::reopen(store, &hex(parent)).unwrap();
    let prior = read(&graph, count) as usize;
    let value = learn(&lesson((prior + 1) % WIDTH, 700)).unwrap();
    commit(
        store,
        &[parent],
        &[Edit::PutNode(
            count + 1,
            node(count + 1, "Select", value as u64),
        )],
    )
    .unwrap()
}

pub fn resume(dir: &Path, expected: &str) -> Result<Json> {
    let start = Instant::now();
    let repo = Repository::open(&dir.join("model"), Durability::System)?;
    let pin = repo.head("model")?.ok_or("missing parent")?;
    if hex(pin) != expected {
        return Err("stale parent".into());
    }
    let store = repo.load(Verify::Now)?;
    let graph = replay::reopen(&store, expected)?;
    let n = graph.counts()?.0;
    let reopen_ns = start.elapsed().as_nanos();
    let (next, continue_ns) = timed(|| continue_from(&store, pin, n));
    Ok(json!({"reopen_ns":reopen_ns,"continue_ns":continue_ns,"next":hex(next.pin())}))
}

fn revisions(dir: &Path, slots: &[u64], n: usize) -> Result<Json> {
    let mut store = Store::new();
    let start = Instant::now();
    let first = load(
        &store,
        [1; 32],
        slots.iter().enumerate().map(|(i, &v)| {
            let id = i as u64 + 1;
            Ok((id, node(id, "Select", v), vec![]))
        }),
    )?;
    let encoded = first.segment().bytes().len();
    let mut repo = Repository::create(&dir.join("model"), Durability::System)?;
    let parent = repo.publish_packed("model", &first, &[])?;
    let save_ns = start.elapsed().as_nanos();
    drop(repo);
    let disk = bytes(dir)?;
    first.admit(&mut store)?;
    let expected = hex(continue_from(&store, parent, slots.len() as u64).pin());
    let resumed = resume(dir, &hex(parent))?;
    assert_eq!(resumed["next"], expected);
    let mut tip = parent;
    let mut delta_bytes = 0;
    let start = Instant::now();
    for i in 0..n {
        let idx = i % slots.len();
        let id = idx as u64 + 1;
        let changed = learn(&lesson((slots[idx] as usize + 1) % WIDTH, i as u64)).unwrap();
        let next = commit(
            &store,
            &[tip],
            &[Edit::PutNode(id, node(id, "Select", changed as u64))],
        )?;
        delta_bytes += next.segment().bytes().len();
        tip = next.admit(&mut store)?;
    }
    let revise_ns = start.elapsed().as_nanos();
    let g = replay::reopen(&store, &hex(tip))?;
    for (i, &value) in slots.iter().enumerate() {
        assert_eq!(
            read(&g, i as u64 + 1),
            (value + u64::from(i < n)) % WIDTH as u64
        );
    }
    Ok(
        json!({"revisions":n,"parent":hex(parent),"tip":hex(tip),"checkpoint_bytes":disk,
        "segment_bytes":encoded,"bytes_per_rule":disk as f64/slots.len() as f64,
        "edit_segment_bytes":delta_bytes,"save_ns":save_ns,"in_memory_revise_ns":revise_ns,
        "verified_reload":resumed}),
    )
}

pub fn measure(scale: &str, dir: &Path) -> Result<Json> {
    let (observations, rules, changes, opportunities) = match scale {
        "small" => (1_000, 10, 10, 10),
        "medium" => (100_000, 1_000, 1_000, 1_000),
        "large" => (1_000_000, 100_000, 10_000, 100_000),
        _ => return Err("unknown scale".into()),
    };
    fs::create_dir(dir)?;
    let rows: Vec<_> = (0..observations)
        .map(|i| {
            let slot = (i % rules) % WIDTH;
            lesson(slot, i as u64)[(i / rules) % 2]
        })
        .collect();
    let (slots, fit_ns) = timed(|| {
        let mut masks = vec![ALL; rules];
        for (i, row) in rows.iter().enumerate() {
            let m = &mut masks[i % rules];
            *m = constrain(*m, row);
        }
        masks
            .into_iter()
            .map(|m| {
                assert_eq!(m.count_ones(), 1);
                u64::from(m.trailing_zeros())
            })
            .collect::<Vec<_>>()
    });
    drop(rows);
    assert!(slots
        .iter()
        .enumerate()
        .all(|(i, &x)| x as usize == i % WIDTH));
    let qualification = accounting(observations);
    let storage = revisions(dir, &slots, changes)?;
    let intervention = comparisons(opportunities);
    Ok(
        json!({"scale":scale,"observations":observations,"acquired":rules,"fit_ns":fit_ns,
        "qualification":qualification,"storage":storage,"intervention":intervention}),
    )
}
