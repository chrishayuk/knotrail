//! Development check of selection multiplicity. Input signs are independent
//! across groups under the sign null. No independence across keys is assumed.
use serde_json::json;
fn tail(wins: usize, n: usize) -> f64 {
    // Complete fair-sign tail, exact integer counts through 120 origins.
    assert!(wins <= n && n <= 120);
    let mut term = 1u128;
    let mut sum = 0;
    for i in 0..=n {
        if i >= wins {
            sum += term
        }
        term = term * (n - i) as u128 / (i + 1) as u128;
    }
    sum as f64 / (1u128 << n) as f64
}
fn decisions(p: &[f64]) -> [usize; 3] {
    let m = p.len();
    let mut q = p.to_vec();
    q.sort_by(f64::total_cmp);
    let raw = q.iter().filter(|&&x| x <= 0.05).count();
    let holm = q
        .iter()
        .enumerate()
        .take_while(|(i, x)| **x <= 0.05 / (m - i) as f64)
        .count();
    let h: f64 = (1..=m).map(|i| 1. / i as f64).sum();
    let by = q
        .iter()
        .enumerate()
        .filter_map(|(i, &x)| (x <= 0.05 * (i + 1) as f64 / (m as f64 * h)).then_some(i + 1))
        .next_back()
        .unwrap_or(0);
    [raw, holm, by]
}
fn main() {
    let mut seed = 72491u64;
    let mut next = || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };
    let mut out = vec![];
    for planted in [false, true] {
        let mut any = [0; 3];
        let mut found = [0; 3];
        let mut total = [0; 3];
        let mut invalid = 0;
        for _ in 0..1024 {
            let mut p = vec![];
            let mut bad = vec![];
            for block in 0..32 {
                let shared = next();
                for key in 0..4 {
                    let source = if key == 0 {
                        shared
                    } else {
                        let mix = next() & next();
                        (shared & !mix) | (next() & mix)
                    };
                    let signs = if planted && block == 0 && key == 0 {
                        u64::MAX
                    } else {
                        source
                    };
                    let wins = (signs & 0xffff_ffff).count_ones() as usize;
                    p.push(tail(wins, 32));
                    bad.push(tail(3 * wins, 96));
                }
            }
            invalid += usize::from(decisions(&bad)[1] > 0);
            for (j, d) in decisions(&p).into_iter().enumerate() {
                let true_hits = usize::from(planted && d > 0);
                total[j] += d;
                found[j] += true_hits;
                any[j] += usize::from(d > true_hits);
            }
        }
        out.push(json!({"worlds":1024,"planted":planted,"any_false_raw_holm_by":any,"true_hits":found,"total":total,"any_holm_pseudoreplicated":invalid}));
    }
    println!("{}", json!(out));
}
#[test]
fn boundaries() {
    assert_eq!(tail(0, 0), 1.);
    assert_eq!(tail(2, 3), 0.5);
    assert_eq!(tail(10, 10), 1. / 1024.);
    assert_eq!(decisions(&[0.01, 0.02, 0.04, 1.]), [3, 1, 0]);
    assert_eq!(decisions(&[1.; 128]), [0; 3]);
}
