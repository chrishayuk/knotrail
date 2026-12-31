//! Information gain from a second paid vote relative to the same primary.
use serde::Serialize;
use std::collections::VecDeque;
#[derive(Serialize, Copy, Clone, Debug, PartialEq)]
pub struct Rule {
    pub memory: usize,
    pub interval: usize,
}
#[derive(Default)]
struct History {
    values: VecDeque<i64>,
    last: Option<usize>,
}
#[derive(PartialEq, Copy, Clone)]
pub enum Policy {
    Delta,
    Raw,
    Different,
    Known,
    Optional,
    First,
    Second,
    Primary,
}
fn choose(
    p: Policy,
    rule: Rule,
    h: &[History; 2],
    t: usize,
    duplicate: [bool; 2],
) -> Option<usize> {
    match p {
        Policy::Primary => return None,
        Policy::First => return Some(0),
        Policy::Second => return Some(1),
        _ => (),
    }
    if p == Policy::Known && duplicate[0] != duplicate[1] {
        return Some(duplicate[0] as usize);
    }
    if p == Policy::Optional && duplicate.iter().all(|x| *x) {
        return None;
    }
    let eligible = |i: usize| p != Policy::Optional || !duplicate[i];
    let mut top = None;
    let mut best = f64::NEG_INFINITY;
    for (i, observations) in h.iter().enumerate() {
        if !eligible(i) {
            continue;
        }
        if observations
            .last
            .is_none_or(|last| rule.interval > 0 && t - last >= rule.interval)
        {
            return Some(i);
        }
        let v =
            observations.values.iter().sum::<i64>() as f64 / (1 + observations.values.len()) as f64;
        if v > best {
            best = v;
            top = Some(i)
        }
    }
    if p == Policy::Optional && best <= 0. {
        None
    } else {
        top
    }
}
#[derive(Default, Serialize)]
pub struct Effects {
    pub net: i64,
    pub paid: i64,
    pub duplicates: i64,
    pub suppressed: i64,
    pub protected: i64,
    pub lost: i64,
    pub correct: i64,
    pub wrong: i64,
    pub assessed: i64,
    pub right_peer: i64,
}
pub fn run(g: &[u8], rule: Rule, p: Policy) -> Effects {
    let mut h = [History::default(), History::default()];
    let mut e = Effects::default();
    for (t, &x) in g.iter().enumerate() {
        // Only the source declarations are visible before the request.
        let pick = choose(p, rule, &h, t, [x & 32 != 0, x & 64 != 0]);
        let a = x & 1 != 0;
        let base = if a { 16 } else { -32 };
        let mut value = base;
        if let Some(i) = pick {
            let b = x & (2 << i) != 0;
            e.paid += 1;
            e.assessed += 1;
            e.duplicates += (x & (8 << i) != 0) as i64;
            e.right_peer += (i == 1) as i64;
            if a != b {
                value = 0;
                e.suppressed += 1;
                if a {
                    e.lost += 1
                } else {
                    e.protected += 1
                }
            }
            value -= 1;
            let credit = if p == Policy::Different {
                (a != b) as i64
            } else if p == Policy::Raw {
                if b {
                    16
                } else {
                    -32
                }
            } else {
                value - base
            };
            h[i].last = Some(t);
            h[i].values.push_back(credit);
            if h[i].values.len() > rule.memory {
                h[i].values.pop_front();
            }
        }
        e.net += value;
        if value > 0 {
            e.correct += 1
        } else if value <= -32 {
            e.wrong += 1
        }
    }
    e
}
pub fn learn(g: &[Vec<u8>]) -> (Rule, Vec<(Rule, i64)>) {
    let mut trials = vec![];
    let mut winner = None;
    let mut high = i64::MIN;
    for memory in [1, 4, 12, 32] {
        for interval in [0, 8, 16, 32] {
            let r = Rule { memory, interval };
            let v = g.iter().map(|s| run(s, r, Policy::Delta).net).sum();
            trials.push((r, v));
            if v > high {
                high = v;
                winner = Some(r)
            }
        }
    }
    (winner.unwrap(), trials)
}
pub fn test(s: &[u8], r: Rule) -> serde_json::Value {
    let mut out = serde_json::json!({});
    for (k, p) in [
        ("delta", Policy::Delta),
        ("raw", Policy::Raw),
        ("declared", Policy::Known),
        ("optional", Policy::Optional),
        ("first", Policy::First),
        ("second", Policy::Second),
        ("primary", Policy::Primary),
    ] {
        out[k] = serde_json::json!(run(s, r, p));
    }
    out["last"] = serde_json::json!(run(s, Rule { memory: 1, ..r }, Policy::Delta));
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn unpurchased_value_cannot_change_state() {
        let r = Rule {
            memory: 32,
            interval: 0,
        };
        let a = run(&[7, 7, 7, 7], r, Policy::First);
        let b = run(&[3, 3, 3, 3], r, Policy::First);
        assert_eq!(a.net, b.net);
        assert_eq!(a.right_peer + b.right_peer, 0);
    }
    #[test]
    fn disclosure_is_independent_of_value() {
        let r = Rule {
            memory: 32,
            interval: 0,
        };
        let undisclosed = run(&[15], r, Policy::Known);
        let declared = run(&[47], r, Policy::Known);
        assert_eq!(undisclosed.net, declared.net);
        assert_eq!((undisclosed.duplicates, declared.duplicates), (1, 0));
        assert_eq!(run(&[0b1111111], r, Policy::Optional).paid, 0);
    }
}
