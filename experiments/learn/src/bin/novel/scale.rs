use super::*;
use std::time::Instant;
fn output(w: &World, id: usize, mut x: u8) -> u8 {
    for shift in 0..5 {
        x = w.maps[(id >> (shift * 4)) & 15][x as usize];
    }
    x
}
fn signal(w: &World, id: usize, width: usize, crowd: bool) -> Signal {
    let mut key = [0; 4];
    if !crowd {
        for (x, y) in key.iter_mut().take(width).enumerate() {
            *y = output(w, id, x as u8);
        }
    }
    key
}

pub fn scale(n: usize, width: usize, crowd: bool, check: bool) -> Value {
    assert!((100..=100_000).contains(&n));
    let w = World::new(111);
    let mut table = Catalogue::new(width, w.revision);
    let t = Instant::now();
    for i in 0..n {
        table.push(signal(&w, i, width, crowd));
    }
    let build = t.elapsed().as_nanos();
    let ids: Vec<_> = (0..128).map(|j| j * (n - 1) / 127).collect();
    let queries: Vec<_> = ids.iter().map(|&i| signal(&w, i, width, crowd)).collect();
    let mut visits = 0;
    let results: Vec<_> = queries
        .iter()
        .map(|&q| table.select(w.revision, &[q], 16, &mut visits))
        .collect();
    let found = ids
        .iter()
        .zip(&results)
        .filter(|(i, r)| r.contains(i))
        .count();
    let mut row = json!({"n":n,"width":width,"crowd":crowd,"entries":n*((1<<width)-1),
        "visits":visits,"recovered":found,"results":knotrail::pin(&serde_json::to_vec(&results).unwrap())});
    if check {
        let all: HashSet<Map> = (0..n)
            .map(|i| std::array::from_fn(|j| output(&w, i, j as u8)))
            .collect();
        assert_eq!(all.len(), n);
        let keys: Vec<_> = (0..n).map(|i| signal(&w, i, width, crowd)).collect();
        for (&q, ids) in queries.iter().zip(results) {
            assert_eq!(ids, promotion::brute(&keys, width, &[q], 16));
        }
    } else {
        let start = Instant::now();
        for &q in queries.iter().cycle().take(4096) {
            black_box(table.select(w.revision, &[black_box(q)], 16, &mut visits));
        }
        row["lookup_ns"] = json!(start.elapsed().as_nanos());
        row["build_ns"] = json!(build);
    }
    row
}
