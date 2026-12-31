//! Three times on a supplied grid. Both children are conditional on a paid observation.
use serde::Serialize;
pub const N: usize = 64;
pub type Tree = [usize; 7];
pub fn fixed([a, b, c]: [usize; 3]) -> Tree {
    [a, b, b, c, c, c, c]
}
fn triples() -> impl Iterator<Item = [usize; 3]> {
    (0..14).flat_map(|a| {
        (a + 1..15).flat_map(move |b| (b + 1..16).map(move |c| [4 * a, 4 * b, 4 * c]))
    })
}
fn positive(s: u64, t: usize) -> bool {
    s & (1 << t) != 0
}
fn deployment(active: &mut bool, ok: bool) -> i64 {
    if !*active {
        return 0;
    }
    *active = ok;
    if ok {
        4
    } else {
        -8
    }
}
#[derive(Default, Serialize, Debug, PartialEq)]
pub struct Score {
    pub net: i64,
    pub audits: i64,
    pub uses: i64,
    pub good: i64,
    pub bad: i64,
    pub recovered: i64,
    pub last_audit: i64,
    pub lessons: i64,
    pub acquired: i64,
    pub child_tests: i64,
    pub child_correct: i64,
}
#[derive(Default)]
struct Child([Option<bool>; 2]);
impl Child {
    fn teach(&mut self, x: usize, y: bool) {
        self.0[x] = Some(y)
    }
    fn run(&self, x: usize) -> Option<bool> {
        self.0[x]
    }
}
pub fn play(s: u64, tree: Option<&Tree>, historical: bool, promote: bool, flip: bool) -> Score {
    let mut m = Score::default();
    let mut active = false;
    let mut node = 0;
    let mut child = Child::default();
    for t in 0..N {
        let ok = positive(s, t);
        if tree.is_some_and(|p| node < 7 && p[node] == t) {
            m.audits += 1;
            m.net -= 1;
            m.last_audit = t as i64;
            active = ok;
            node = 2 * node + 1 + ok as usize;
        } else if active || historical {
            active = true;
            m.net += deployment(&mut active, ok);
            m.uses += 1;
            if ok {
                m.good += 1;
                if promote {
                    // A different Boolean environment per episode. Only verified executions supply lessons.
                    let x = t % 2;
                    let response = (x == 1) ^ flip;
                    child.teach(x, response);
                    m.lessons += 1;
                }
            } else {
                m.bad += 1
            }
        }
    }
    m.recovered = (m.good > 0) as i64;
    if child.0.iter().all(Option::is_some) {
        m.acquired = 1;
        for x in 0..2 {
            m.child_tests += 1;
            m.child_correct += (child.run(x) == Some((x == 1) ^ flip)) as i64;
        }
    }
    m
}
// Partition by observable paid signs. Previous audit time and result determine
// the starting state. Future unobserved signs cannot influence routing.
fn solve(rows: &[u64], start: usize, active: bool, i: usize, work: &mut u64) -> (i64, Tree) {
    let mut best = i64::MIN;
    let mut winner = [0; 7];
    let remain = if i == 0 {
        3
    } else if i < 3 {
        2
    } else {
        1
    };
    for k in start..=16 - remain {
        let t = k * 4;
        let mut score = 0;
        let mut groups = [vec![], vec![]];
        for &s in rows {
            let mut on = active;
            for h in (if start == 0 { 0 } else { (start - 1) * 4 + 1 })..t {
                score += deployment(&mut on, positive(s, h));
                *work += 1;
            }
            let obs = positive(s, t);
            score -= 1;
            *work += 1;
            if remain == 1 {
                on = obs;
                for h in t + 1..N {
                    score += deployment(&mut on, positive(s, h));
                    *work += 1
                }
            } else {
                groups[obs as usize].push(s)
            }
        }
        let mut tree = [0; 7];
        tree[i] = t;
        if remain > 1 {
            for (j, g) in groups.iter().enumerate() {
                let (v, sub) = solve(g, k + 1, j == 1, i * 2 + 1 + j, work);
                score += v;
                for (a, b) in tree.iter_mut().zip(sub) {
                    *a += b
                }
            }
        }
        if score > best {
            best = score;
            winner = tree
        }
    }
    (best, winner)
}
#[derive(Serialize, Debug, PartialEq)]
pub struct Fit {
    pub adaptive: Tree,
    pub best: Tree,
    pub constrained: Tree,
    pub scores: [i64; 3],
    pub branching_steps: u64,
    pub fixed_steps: u64,
}
pub fn learn(rows: &[u64]) -> Fit {
    let mut work = 0;
    let (v, adaptive) = solve(rows, 0, false, 0, &mut work);
    let mut scores = [v, i64::MIN, i64::MIN];
    let mut best = [0; 7];
    let mut constrained = best;
    assert_eq!(
        v,
        rows.iter()
            .map(|&s| play(s, Some(&adaptive), false, false, false).net)
            .sum::<i64>()
    );
    for times in triples() {
        let tree = fixed(times);
        let total = rows
            .iter()
            .map(|&s| play(s, Some(&tree), false, false, false).net)
            .sum();
        if total > scores[1] {
            best = tree;
            scores[1] = total
        }
        if times[2] == 60 && total > scores[2] {
            constrained = tree;
            scores[2] = total
        }
    }
    assert!(v >= scores[1]);
    Fit {
        adaptive,
        best,
        constrained,
        scores,
        branching_steps: work,
        fixed_steps: rows.len() as u64 * 64 * 560,
    }
}
pub fn test(s: u64, fit: &Fit, flip: bool) -> serde_json::Value {
    let mut out = serde_json::json!({});
    for (name, tr) in [
        ("learned", fit.adaptive),
        ("fixed", fit.best),
        ("constrained", fit.constrained),
        ("periodic", fixed([16, 32, 48])),
        ("reserve", fixed([4, 28, 60])),
        ("exponential", fixed([8, 24, 56])),
        ("early", fixed([0, 4, 8])),
    ] {
        let x = play(s, Some(&tr), false, true, flip);
        assert_eq!(x.audits, 3);
        out[name] = serde_json::json!(x);
    }
    out["denied"] = serde_json::json!(play(s, Some(&fit.adaptive), false, false, flip));
    out["historical"] = serde_json::json!(play(s, None, true, true, flip));
    out["skip"] = serde_json::json!(play(s, None, false, true, flip));
    let mut net = 0;
    let mut child = 0;
    let mut recovered = 0;
    let mut calls = 0;
    for t in triples() {
        let x = play(s, Some(&fixed(t)), false, true, flip);
        net += x.net;
        child += x.acquired;
        recovered += x.recovered;
        calls += x.uses;
    }
    out["random"] = serde_json::json!({"net":net as f64/560.,"acquired":child as f64/560.,"recovered":recovered as f64/560.,"uses":calls as f64/560.,"audits":3});
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn no_observation_after_last_audit() {
        for schedule in triples() {
            let tr = fixed(schedule);
            assert_eq!(
                play(0, Some(&tr), false, true, true),
                play(u64::MAX << 61, Some(&tr), false, true, true)
            );
        }
    }
    #[test]
    fn promotion_changes_child_only() {
        let tree = fixed([0, 4, 8]);
        let a = play(u64::MAX, Some(&tree), false, true, false);
        let b = play(u64::MAX, Some(&tree), false, false, false);
        assert_eq!((a.net, a.uses, a.audits), (b.net, b.uses, b.audits));
        assert_eq!((a.acquired, a.child_correct, b.acquired), (1, 2, 0));
    }
    #[test]
    fn unseen_paths_still_have_three_valid_probes() {
        let f = learn(&[0; 4]);
        for i in 0..3 {
            for j in [2 * i + 1, 2 * i + 2] {
                assert!(f.adaptive[i] < f.adaptive[j] && f.adaptive[j] <= 60);
            }
        }
        assert_eq!(f.scores, [-12, -12, -12]);
    }
}
