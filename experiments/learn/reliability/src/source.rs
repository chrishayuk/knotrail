//! Causal three-seller decisions. The scorer alone has the complete opportunity.
use learn_persistence::Model;
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Offer {
    pub roots: [i64; 3],
    pub band: [i64; 3],
    pub fees: [i64; 3],
    pub signs: [i64; 3],
    pub target: i64,
}

#[derive(Clone, Copy, Serialize, Deserialize, PartialEq, Debug)]
pub struct Rule {
    pub memory: usize,
    pub revisit: usize,
    pub invert: bool,
    pub pair: bool,
    pub aware: bool,
    pub stop: bool,
}
pub fn rules() -> Vec<Rule> {
    let mut v = vec![];
    for memory in [6, 12, 24] {
        for revisit in [0, 8, 16] {
            for invert in [false, true] {
                for pair in [false, true] {
                    v.push(Rule {
                        memory,
                        revisit,
                        invert,
                        pair,
                        aware: true,
                        stop: true,
                    })
                }
            }
        }
    }
    v
}
#[derive(Default)]
struct Source {
    hits: VecDeque<bool>,
    bills: VecDeque<i64>,
    last: Option<usize>,
}
impl Source {
    fn belief(&self, band: i64, rule: Rule) -> (f64, f64) {
        // Symmetric shrinkage towards chance. A seller's posted band is a noisy prior on price.
        let p =
            (1. + self.hits.iter().filter(|&&v| v).count() as f64) / (2. + self.hits.len() as f64);
        let fee = (band + self.bills.iter().sum::<i64>()) as f64 / (self.bills.len() + 1) as f64;
        (if !rule.invert && p < 0.5 { 0.5 } else { p }, fee)
    }
    fn record(&mut self, step: usize, fee: i64, hit: Option<bool>, r: Rule) {
        self.last = Some(step);
        self.bills.push_back(fee);
        if self.bills.len() > r.memory {
            self.bills.pop_front();
        }
        if let Some(h) = hit {
            self.hits.push_back(h);
            if self.hits.len() > r.memory {
                self.hits.pop_front();
            }
        }
    }
}
fn action(p: f64) -> i64 {
    if p > 2. / 3. {
        1
    } else if p < 1. / 3. {
        -1
    } else {
        0
    }
}
fn expected(p: f64) -> f64 {
    (120. * p.max(1. - p) - 80.).max(0.)
}
fn combine(p: f64, q: f64) -> (f64, f64) {
    let a = p * q + (1. - p) * (1. - q);
    (p * q / a, p * (1. - q) / (1. - a))
}
fn pair_value(p: f64, q: f64) -> f64 {
    let (same, diff) = combine(p, q);
    let a = p * q + (1. - p) * (1. - q);
    a * expected(same) + (1. - a) * expected(diff)
}
#[derive(Default, Serialize, Debug)]
pub struct Total {
    pub correct: i64,
    pub wrong: i64,
    pub abstain: i64,
    pub net: i64,
    pub charged: i64,
    pub calls: [i64; 3],
    pub errors: [i64; 3],
    pub second: i64,
    pub duplicates: i64,
    pub reversed: i64,
    pub predicted_fee: f64,
    pub abs_price_error: f64,
    pub forecast: f64,
    pub checks: i64,
    pub recovered: i64,
    pub rested: i64,
    pub labels: i64,
}
#[derive(Serialize)]
pub struct Step {
    pub pull: Vec<usize>,
    pub confidence: [f64; 3],
    pub predicted: [f64; 3],
    pub marginal: f64,
    pub action: i64,
    pub observed: Vec<i64>,
    pub charged: i64,
    pub feedback: Option<i64>,
    pub audit: bool,
}
type Plan = (Vec<usize>, f64, bool);
fn choose(
    state: &[Source; 3],
    r: Rule,
    step: usize,
    roots: [i64; 3],
    p: [f64; 3],
    cost: [f64; 3],
) -> Plan {
    let mut best = (vec![], if r.stop { 0. } else { f64::NEG_INFINITY }, false);
    for i in 0..3 {
        let v = expected(p[i]) - cost[i];
        if v > best.1 {
            best = (vec![i], v, false)
        }
        if r.pair {
            for j in i + 1..3 {
                if r.aware && roots[i] == roots[j] {
                    continue;
                }
                let v = pair_value(p[i], p[j]) - cost[i] - cost[j];
                if v > best.1 {
                    best = (vec![i, j], v, false)
                }
            }
        }
    }
    // Obtain two training labels for every source, then refresh only if sufficiently old.
    for i in 0..3 {
        if state[i].hits.len() < 2
            || (r.revisit != 0 && state[i].last.is_some_and(|t| step - t >= r.revisit))
        {
            return (vec![i], -cost[i], true);
        }
    }
    best
}
pub enum Arm<'a> {
    Adaptive(Rule),
    Fixed(usize),
    Incumbent(&'a Model, usize),
    Off,
}
pub fn run(rows: &[Offer], arm: Arm, trace: bool) -> (Total, Vec<Step>) {
    let mut state: [Source; 3] = Default::default();
    let mut total = Total::default();
    let mut log = vec![];
    let mut history = vec![];
    let mut inactive = false;
    for (t, row) in rows.iter().enumerate() {
        let r = match arm {
            Arm::Adaptive(r) => r,
            _ => Rule {
                memory: 12,
                revisit: 0,
                invert: false,
                pair: false,
                aware: true,
                stop: false,
            },
        };
        let beliefs: [(f64, f64); 3] = std::array::from_fn(|i| state[i].belief(row.band[i], r));
        let p = beliefs.map(|x| x.0);
        let fees = beliefs.map(|x| x.1);
        let (pull, marginal, audit) = match arm {
            Arm::Adaptive(_) => choose(&state, r, t, row.roots, p, fees),
            Arm::Off => (vec![], 0., false),
            Arm::Fixed(i) => (vec![i], 120. * p[i] - 80. - fees[i], false),
            Arm::Incumbent(_, k) => (vec![k], 0., false),
        };
        // Only access the purchased results and actual bills after selection.
        let observed: Vec<_> = pull.iter().map(|&i| row.signs[i]).collect();
        let answer = match (&arm, pull.as_slice()) {
            (_, []) => 0,
            (Arm::Incumbent(m, _), [i]) => {
                history.push(row.signs[*i]);
                m.quote(&history, 1).unwrap().first_action
            }
            (Arm::Fixed(_), [i]) => row.signs[*i],
            _ => answer(&pull, &observed, p, audit),
        };
        let feedback = if audit || answer != 0 {
            Some(row.target)
        } else {
            None
        };
        if audit {
            total.checks += 1;
        }
        if answer == 0 {
            total.abstain += 1;
        } else if answer == row.target {
            total.correct += 1;
            total.net += 40;
        } else {
            total.wrong += 1;
            total.net -= 80;
        }
        if inactive && answer != 0 {
            total.recovered += 1;
        }
        inactive = answer == 0;
        if pull.is_empty() {
            total.rested += 1
        }
        total.labels += feedback.is_some() as i64;
        total.forecast += marginal;
        if pull.len() == 2 {
            total.second += 1;
            total.duplicates += (row.roots[pull[0]] == row.roots[pull[1]]) as i64;
        }
        if pull.len() == 1 && answer != 0 && answer != observed[0] {
            total.reversed += 1;
        }
        let mut charged = 0;
        for &i in &pull {
            let fee = row.fees[i];
            charged += fee;
            total.calls[i] += 1;
            total.errors[i] += (row.signs[i] != row.target) as i64;
            total.predicted_fee += fees[i];
            total.abs_price_error += (fees[i] - fee as f64).abs();
            state[i].record(t, fee, feedback.map(|x| x == row.signs[i]), r);
        }
        total.charged += charged;
        total.net -= charged;
        if trace {
            log.push(Step {
                pull,
                confidence: p,
                predicted: fees,
                marginal,
                action: answer,
                observed,
                charged,
                feedback,
                audit,
            })
        }
    }
    (total, log)
}
fn answer(pull: &[usize], observed: &[i64], p: [f64; 3], audit: bool) -> i64 {
    if audit || pull.is_empty() {
        return 0;
    }
    match pull {
        [i] => action(p[*i]) * observed[0],
        [i, j] => {
            let (a, b) = combine(p[*i], p[*j]);
            action(if observed[0] == observed[1] { a } else { b }) * observed[0]
        }
        _ => unreachable!(),
    }
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Seen {
    roots: [i64; 3],
    band: [i64; 3],
    pull: Vec<usize>,
    fees: Vec<i64>,
    observed: Vec<i64>,
    feedback: Option<i64>,
}
pub fn next(
    r: Rule,
    history: &[Seen],
    roots: [i64; 3],
    band: [i64; 3],
) -> crate::R<serde_json::Value> {
    if history.len() >= 128 {
        return Err("stream too long".into());
    }
    let mut state: [Source; 3] = Default::default();
    for t in 0..=history.len() {
        let (origins, prices) = history.get(t).map_or((roots, band), |s| (s.roots, s.band));
        if !prices.iter().all(|v| (0..=1000).contains(v)) {
            return Err("invalid price band".into());
        }
        let beliefs: [(f64, f64); 3] = std::array::from_fn(|i| state[i].belief(prices[i], r));
        let p = beliefs.map(|v| v.0);
        let fees = beliefs.map(|v| v.1);
        let (pull, marginal, audit) = choose(&state, r, t, origins, p, fees);
        let Some(h) = history.get(t) else {
            let cases: Vec<_> = (0..1 << pull.len())
                .map(|bits| {
                    let signs = (0..pull.len())
                        .map(|j| if bits & (1 << j) == 0 { -1 } else { 1 })
                        .collect::<Vec<_>>();
                    serde_json::json!({"signs":signs,"action":answer(&pull,&signs,p,audit)})
                })
                .collect();
            return Ok(
                serde_json::json!({"pull":pull,"confidence":p,"predicted":fees,"marginal":marginal,"audit":audit,"responses":cases}),
            );
        };
        if h.pull != pull
            || h.fees.len() != pull.len()
            || h.observed.len() != pull.len()
            || !h.fees.iter().all(|x| (0..=1000).contains(x))
            || h.observed.iter().any(|v| v.abs_diff(0) != 1)
        {
            return Err("unissued observation".into());
        }
        let labelled = audit || answer(&pull, &h.observed, p, audit) != 0;
        if labelled != h.feedback.is_some() || h.feedback.is_some_and(|x| x.abs_diff(0) != 1) {
            return Err("invalid feedback".into());
        }
        for (j, &i) in pull.iter().enumerate() {
            state[i].record(t, h.fees[j], h.feedback.map(|x| x == h.observed[j]), r);
        }
    }
    unreachable!()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn common_ancestry() {
        let mut state: [Source; 3] = Default::default();
        let r = Rule {
            memory: 12,
            revisit: 0,
            invert: true,
            pair: true,
            aware: true,
            stop: true,
        };
        for s in &mut state {
            for t in 0..2 {
                s.record(t, 1, Some(true), r)
            }
        }
        let plan = |roots| choose(&state, r, 2, roots, [0.75, 0.75, 0.5], [1., 1., 30.]).0;
        assert_eq!(plan([0, 1, 2]), vec![0, 1]);
        assert_eq!(plan([0, 0, 2]).len(), 1);
    }
    #[test]
    fn censoring() {
        let x = Offer {
            roots: [0, 1, 2],
            band: [3, 18, 4],
            fees: [3, 18, 4],
            signs: [1, 1, 1],
            target: 1,
        };
        let mut y = x.clone();
        y.fees[2] = 900;
        y.signs[2] = -1;
        let r = rules()[0];
        let trace = |x: Offer| serde_json::to_string(&run(&[x], Arm::Adaptive(r), true).1).unwrap();
        assert_eq!(trace(x), trace(y));
    }
    #[test]
    fn refusal_does_not_become_a_label() {
        let mut s = Source::default();
        let r = rules()[0];
        s.record(0, 5, None, r);
        assert_eq!(s.belief(3, r), (0.5, 4.));
        assert!(s.hits.is_empty());
    }
}
