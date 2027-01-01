//! Exhaust a small score alphabet including absence, then perturb identities.
use knotrail_learn::{qualify, qualify_scores};

#[test]
fn coverage_partitions_and_reversal_agree_across_scales() {
    let symbols = [None, Some(-2i64), Some(0), Some(5)];
    // All three-case panels in both arms, with independent missingness.
    for code in 0..4096usize {
        let panel = |bits: usize| {
            (0..3)
                .map(|i| (format!("id{i}"), symbols[(bits >> (2 * i)) & 3]))
                .collect::<Vec<_>>()
        };
        let a = panel(code);
        let b = panel(code >> 6);
        let m = qualify(&a, &b).unwrap();
        let reverse = qualify(&b, &a).unwrap();
        assert_eq!(m.net, -reverse.net);
        assert_eq!(m.gross_gain, reverse.gross_loss);
        assert_eq!(m.improved, reverse.degraded);
        assert_eq!(m.lost_coverage, reverse.gained_coverage);
        assert_eq!(m.equal + m.improved + m.degraded, m.scored_pairs);
        assert_eq!(
            m.scored_pairs + m.gained_coverage + m.lost_coverage + m.both_absent,
            3
        );
        let mut net = 0;
        let mut both = 0;
        for ((_, left), (_, right)) in a.iter().zip(&b) {
            if let (Some(x), Some(y)) = (left, right) {
                net += i128::from(y - x);
                both += 1;
            }
        }
        assert_eq!((m.net, m.scored_pairs), (net, both));
        let scale = |cases: Vec<(String, Option<i64>)>| {
            cases
                .into_iter()
                .map(|(k, x)| (k, x.map(|v| v as f64 / 4.)))
                .collect::<Vec<_>>()
        };
        let real = qualify_scores(&scale(a), &scale(b)).unwrap();
        assert_eq!(real.net, m.net as f64 / 4.);
        assert_eq!(
            (real.improved, real.degraded, real.both_absent),
            (m.improved, m.degraded, m.both_absent)
        );
    }
}

#[test]
fn identical_scores_still_require_distinct_ordered_ids() {
    let rows: Vec<_> = (0..32).map(|i| (i.to_string(), Some(7))).collect();
    for i in 0..rows.len() {
        let mut changed = rows.clone();
        changed.swap(i, (i + 1) % rows.len());
        assert!(qualify(&rows, &changed).is_err());
        changed[i].0 = changed[(i + 1) % rows.len()].0.clone();
        assert!(qualify(&changed, &changed).is_err());
    }
}
