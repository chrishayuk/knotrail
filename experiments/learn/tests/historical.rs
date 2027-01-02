//! Independent finite experiments. See HISTORICAL.md for their scope.
use knotrail::ordered2::{commit, Body, Edit, Store, Value};
use knotrail_learn::{qualify, qualify_scores, replay};

#[test]
fn linear_needs_independent_samples_then_extrapolates() {
    for (a, b) in [(3., 7.), (-2., 5.)] {
        let target = |x: f64| a * x + b;
        let (mut n, mut sx, mut sy, mut sxx, mut sxy) = (0., 0., 0., 0., 0.);
        for x in [1., 1., -1., 2.] {
            let y = target(x);
            n += 1.;
            sx += x;
            sy += y;
            sxx += x * x;
            sxy += x * y;
            let determinant = n * sxx - sx * sx;
            assert_eq!(determinant == 0., n <= 2.);
            if determinant == 0. {
                continue;
            }
            let slope = (n * sxy - sx * sy) / determinant;
            let intercept = (sy - slope * sx) / n;
            assert_eq!((slope, intercept), (a, b));
            let score = |m: f64, c: f64| {
                [-12., -7., 9., 13.].map(|t| (t.to_string(), Some(-(m * t + c - target(t)).abs())))
            };
            let delta = qualify_scores(&score(0., sy / n), &score(slope, intercept)).unwrap();
            assert_eq!((delta.improved, delta.gross_loss), (4, 0.));
        }
    }
}

type Rule = fn(i64, i64) -> i64;

fn grid() -> impl Iterator<Item = (i64, i64)> {
    (-2..=2).flat_map(|x| (-2..=2).map(move |y| (x, y)))
}

// Enumerate ordered products by length, then lexicographically. A region
// is a single search atom, even when evaluating it requires several inputs.
fn search(atoms: &[Rule], target: Rule, budget: usize) -> Option<(usize, Vec<Rule>)> {
    let mut trials = 0;
    for length in 1..=4 {
        for mut index in 0..atoms.len().pow(length) {
            if trials == budget {
                return None;
            }
            trials += 1;
            let mut factors = Vec::new();
            for _ in 0..length {
                factors.push(atoms[index % atoms.len()]);
                index /= atoms.len();
            }
            factors.reverse();
            if grid().all(|(x, y)| product(&factors, x, y) == target(x, y)) {
                return Some((trials, factors));
            }
        }
    }
    None
}

fn product(factors: &[Rule], x: i64, y: i64) -> i64 {
    factors.iter().map(|f| f(x, y)).product()
}

const RAW: [Rule; 2] = [|x, _| x, |_, y| y];

#[test]
fn discover_separates_enumeration_limit_from_missing_operation() {
    let targets: [Rule; 3] = [|x, y| x * y, |x, y| x * x * y, |x, y| x + y];
    let scores = |budget| {
        let mut cases = vec![];
        for (id, target) in targets.into_iter().enumerate() {
            let fit = search(&RAW, target, budget);
            for (x, y) in [(3, 4), (-7, 5), (6, -9)] {
                let score = fit
                    .as_ref()
                    .map(|(_, f)| -(target(x, y) - product(f, x, y)).abs());
                cases.push((format!("{id}/{x}/{y}"), score));
            }
        }
        cases
    };
    let full = scores(30);
    assert_eq!(full.iter().filter(|(_, s)| *s == Some(0)).count(), 6);
    let m = qualify(&scores(6), &full).unwrap();
    assert_eq!((m.equal, m.gained_coverage, m.both_absent), (3, 3, 3));
}

#[test]
fn reuse_helps_matching_tasks_and_can_displace_other_solutions() {
    let costs = |atoms: &[Rule]| {
        let tasks: [Rule; 4] = [
            |x, y| x * y * y,
            |_, y| y * y,
            |x, y| x * x * y * y,
            |_, y| y * y * y,
        ];
        tasks
            .into_iter()
            .enumerate()
            .map(|(id, target)| {
                let score = search(atoms, target, 12).map(|(trials, _)| -(trials as i64));
                (id.to_string(), score)
            })
            .collect::<Vec<_>>()
    };
    let empty = costs(&RAW);
    let useful = costs(&[RAW[0], RAW[1], |x, y| x * y]);
    let irrelevant = costs(&[RAW[0], RAW[1], |x, y| x + y]);
    let m = qualify(&empty, &useful).unwrap();
    assert_eq!(
        (m.gross_gain, m.gross_loss, m.gained_coverage, m.both_absent),
        (1, 2, 1, 1)
    );
    let m = qualify(&empty, &irrelevant).unwrap();
    assert_eq!((m.lost_coverage, m.degraded, m.gained_coverage), (1, 1, 0));
}

#[test]
fn replace_locates_a_fault_that_largest_ablation_misses() {
    // Truth is 7x + yz, initial prediction 7x + y. Test each term times z.
    let mut attribution = [0; 2];
    let mut ablation = [0; 2];
    for (x, y) in grid() {
        for z in [0, 2] {
            let residual = 7 * x + y * z - (7 * x + y);
            for (i, term) in [7 * x, y].into_iter().enumerate() {
                attribution[i] += residual * term * (z - 1);
                ablation[i] += (residual + term).pow(2) - residual.pow(2);
            }
        }
    }
    assert!(ablation[0] > ablation[1] && ablation[1] > 0);
    assert_eq!(attribution, [0, 100]);
    let selected = usize::from(attribution[1].abs() > attribution[0].abs());
    let score = |replace: Option<usize>| {
        let mut cases = vec![];
        for (x, y) in grid() {
            for z in [-1, 3] {
                let mut terms = [7 * x, y];
                if let Some(i) = replace {
                    terms[i] *= z;
                }
                let loss = (7 * x + y * z - terms.iter().sum::<i64>()).pow(2);
                cases.push((format!("{x}/{y}/{z}"), Some(-loss)));
            }
        }
        cases
    };
    let m = qualify(&score(None), &score(Some(selected))).unwrap();
    assert_eq!((m.improved, m.equal, m.net), (40, 10, 400));
    assert!(qualify(&score(None), &score(Some(0))).unwrap().net < 0);
}

#[test]
fn hypotheses_a_disagreement_probe_resolves_a_binary_stream() {
    let mut powers = vec![1, 2, 3];
    for x in [0_i64, 1, 1, 0, 1] {
        powers.retain(|&p| x.pow(p) == x * x);
    }
    assert_eq!(powers.len(), 3);
    let first = powers[0];
    let probe = (-3_i64..=3)
        .find(|x| powers.iter().any(|&p| x.pow(p) != x.pow(first)))
        .unwrap();
    powers.retain(|&p| probe.pow(p) == probe * probe);
    assert_eq!(powers, [2]);
    let score = |p| {
        (-5_i64..=5)
            .map(|x| (x.to_string(), Some(i64::from(x.pow(p) == x * x))))
            .collect::<Vec<_>>()
    };
    let m = qualify(&score(first), &score(powers[0])).unwrap();
    assert_eq!((m.improved, m.equal, m.degraded), (9, 2, 0));
}

#[test]
fn substitution_equivalence_from_origin_does_not_ensure_late_equivalence() {
    let values = [4, -1, 2, 7, -3, 5];
    let control = (0..values.len())
        .map(|i| (i.to_string(), Some(values[..=i].iter().sum::<i64>())))
        .collect::<Vec<_>>();
    let candidate = |start: usize, carry: i64| {
        let mut sum = carry;
        let mut cases = vec![];
        for (i, x) in values.iter().enumerate().skip(start) {
            sum += x;
            cases.push((i.to_string(), Some(sum)));
        }
        cases
    };
    assert_eq!(qualify(&control, &candidate(0, 0)).unwrap().equal, 6);
    let reset = qualify(&control[3..], &candidate(3, 0)).unwrap();
    assert_eq!((reset.degraded, reset.gross_loss), (3, 15));
    assert_eq!(qualify(&control[3..], &candidate(3, 5)).unwrap().equal, 3);
}

#[test]
fn continuation_replays_the_corrected_revision_and_detects_stale_state() {
    let mut store = Store::new();
    let mut save = |parents: &[knotrail::Pin], sum| {
        let body = Body::new("Accumulator", 1, &[("sum", Value::Int(sum))]).unwrap();
        commit(&store, parents, &[Edit::PutNode(1, body)])
            .unwrap()
            .admit(&mut store)
            .unwrap()
    };
    let initial = save(&[], 0);
    let stale = save(&[initial], 7);
    let corrected = save(&[stale], 4);
    // The earlier value was revised from 7 to 4. Both pins remain readable.
    let resume = |pin: knotrail::Pin| {
        let id = pin.iter().map(|b| format!("{b:02x}")).collect::<String>();
        let graph = replay::reopen(&store, &id).unwrap();
        let Some(Value::Int(mut sum)) = graph.get(1).unwrap().record.get("sum") else {
            panic!("missing sum")
        };
        [2, -3, 5].map(|x| {
            sum += x;
            sum
        })
    };
    assert_eq!(resume(corrected), [6, 3, 8]);
    assert_eq!(resume(stale), [9, 6, 11]);
    assert_eq!(resume(corrected), resume(initial).map(|v| v + 4));
}
