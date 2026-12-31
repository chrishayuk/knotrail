//! Repeated binary planning opportunities at INVENT-006 prices.
#![forbid(unsafe_code)]
use serde_json::{json, Value};
use std::collections::VecDeque;

const PHASE: usize = 24;
const N: usize = 3 * PHASE;
const STREAMS: usize = 32;
#[derive(Copy, Clone)]
struct Prices {
    common: i64,
    plan: i64,
    old: i64,
    new: i64,
    sibling: i64,
}
impl Prices {
    fn read() -> Self {
        let r: Value = serde_json::from_str(include_str!("../native.json")).unwrap();
        let p = Self {
            common: r["common"].as_i64().unwrap(),
            plan: r["plan"].as_i64().unwrap(),
            old: r["blocks"]["same"][0].as_i64().unwrap(),
            new: r["blocks"]["same"][1].as_i64().unwrap(),
            sibling: r["blocks"]["sibling"][0].as_i64().unwrap(),
        };
        assert_eq!(r["blocks"]["sibling"][0], r["blocks"]["sibling"][1]);
        let ledger: i64 = r["ledger"]
            .as_array()
            .unwrap()
            .iter()
            .map(|l| {
                ["search", "pre", "post"]
                    .iter()
                    .map(|&k| l[k].as_i64().unwrap())
                    .sum::<i64>()
            })
            .sum();
        let maintenance: i64 = r["maintenance"]
            .as_object()
            .unwrap()
            .values()
            .map(|v| v.as_i64().unwrap())
            .sum();
        assert_eq!((p.common, p.plan), (ledger, maintenance));
        assert_eq!(
            (p.common, p.plan, p.old, p.new, p.sibling),
            (3285680, 12984908, 16990, 11109, 5371)
        );
        p
    }
}
#[derive(Copy, Clone, Debug, PartialEq)]
enum Panel {
    Stable,
    Reversal,
    Permanent,
    Independent,
    Sibling,
    MissingPair,
    Blackout,
}
use Panel::*;
const PANELS: [Panel; 7] = [
    Stable,
    Reversal,
    Permanent,
    Independent,
    Sibling,
    MissingPair,
    Blackout,
];
#[derive(Copy, Clone, Debug, PartialEq)]
enum Policy {
    Never,
    Always,
    Static,
    Monitor,
    Defer,
    Adapt,
    Conditional,
    Probe,
    Hindsight,
}
use Policy::*;
const POLICIES: [Policy; 9] = [
    Never,
    Always,
    Static,
    Monitor,
    Defer,
    Adapt,
    Conditional,
    Probe,
    Hindsight,
];
fn demand(high: bool) -> i64 {
    if high {
        4096
    } else {
        512
    }
}
fn prior(key: usize) -> bool {
    matches!(key, 1 | 2)
}

struct Rng(u64);
impl Rng {
    fn draw(&mut self, n: u64) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (self.0 >> 32) % n
    }
}
#[derive(Copy, Clone)]
struct Event {
    key: usize,
    count: i64,
    sibling: bool,
    receipt: bool,
    diagnostic_high: bool,
}
fn stream(panel: Panel, seed: usize) -> Vec<Event> {
    let mut rng = Rng(11071 + seed as u64);
    let mut out = Vec::new();
    for _ in 0..N / 4 {
        let mut keys = [0, 1, 2, 3];
        for i in (1..4).rev() {
            keys.swap(i, rng.draw((i + 1) as u64) as usize);
        }
        for key in keys {
            let t = out.len();
            let middle = t / PHASE == 1;
            let coin = rng.draw(2) == 1;
            let high = match panel {
                Reversal | Blackout => prior(key) ^ middle,
                Permanent => prior(key) ^ (t >= PHASE),
                Independent => coin,
                _ => prior(key),
            };
            out.push(Event {
                key,
                count: demand(high),
                sibling: panel == Sibling && middle,
                receipt: panel != Blackout || !middle,
                // Supplied demand sensor. This is a hypothetical source of information.
                diagnostic_high: (high && !(panel == Sibling && middle)) ^ (rng.draw(4) == 0),
            });
        }
    }
    out
}
#[derive(Copy, Clone, Default)]
struct Cell {
    history: u8,
    n: usize,
}
impl Cell {
    fn observe(&mut self, won: bool) {
        self.history = ((self.history << 1) | u8::from(won)) & 7;
        self.n += 1;
    }
    fn predict(self, policy: Policy, base: Option<bool>) -> Option<bool> {
        match policy {
            Never => Some(false),
            Always => Some(true),
            Static | Monitor => base,
            Probe => None,
            Hindsight => unreachable!(),
            _ => {
                let consensus = match (self.n, self.history) {
                    (3.., 0) => Some(false),
                    (3.., 7) => Some(true),
                    _ => None,
                };
                if consensus.is_some() && (policy != Defer || base.is_none()) {
                    return consensus;
                }
                let guess = base?;
                let mask = (1u8 << self.n.min(3)) - 1;
                let agrees = self.history == if guess { mask } else { 0 };
                // A previous disagreement stays in the three-sample buffer until three confirming observations arrive.
                agrees.then_some(guess)
            }
        }
    }
}
#[derive(Default, Debug, PartialEq, Clone)]
struct Stats {
    n: i64,
    invest: i64,
    withdraw: i64,
    miss: i64,
    wrong: i64,
    probe: i64,
    rejected: i64,
    requests: i64,
    updates: i64,
    gross: i64,
    loss: i64,
    baseline: i64,
    initial: i64,
    prior: i64,
    plans: i64,
    service: i64,
    feedback: i64,
    diagnostic: i64,
}
impl Stats {
    fn total(&self) -> i64 {
        self.initial + self.prior + self.plans + self.service + self.feedback + self.diagnostic
    }
    fn value(&self) -> Value {
        assert_eq!(self.baseline - self.total(), self.gross - self.loss);
        json!({"decisions":self.n,"investments":self.invest,"unsupported_or_suspended":self.withdraw,
     "missed_savings":self.miss,"unprofitable_investments":self.wrong,"probes":self.probe,"probed_then_declined":self.rejected,
     "receipt_requests":self.requests,"released":self.updates,
     "gross_saved":self.gross,"gross_added":self.loss,"net_saved":self.gross-self.loss,"total":self.total(),
     "visits":{"initial":self.initial,"prior":self.prior,"plans":self.plans,"service":self.service,"feedback":self.feedback,"diagnostics":self.diagnostic}})
    }
}
#[derive(Copy, Clone)]
struct Config {
    policy: Policy,
    lag: usize,
    full_price: bool,
    missing_pair: bool,
    selected_only: bool,
}

fn run(events: &[Event], p: Prices, c: Config, stats: &mut [Stats; 4]) -> Vec<bool> {
    assert!(c.lag >= 1);
    let monitor = matches!(c.policy, Monitor | Defer | Adapt | Conditional);
    let mut cells = [Cell::default(); 4];
    let mut queue: VecDeque<(usize, usize, bool)> = VecDeque::new();
    let mut actions = Vec::new();
    for (t, event) in events.iter().enumerate() {
        let mut updates = 0;
        while queue.front().is_some_and(|x| x.0 <= t) {
            let (_, key, won) = queue.pop_front().unwrap();
            cells[key].observe(won);
            updates += 1;
        }
        let key = event.key;
        let base = (!(c.missing_pair && key == 2)).then(|| prior(key));
        let vote = if c.policy == Hindsight {
            None
        } else {
            cells[key].predict(c.policy, base)
        };
        let probe = vote.is_none() && matches!(c.policy, Conditional | Probe);
        let diagnostics = if probe { 64 * p.old } else { 0 };
        // Commit before scoring. A purchased cue is the only contemporaneous signal.
        let decision = if probe {
            event.diagnostic_high
        } else {
            vote.unwrap_or(false)
        };
        let (old, new) = if event.sibling {
            (p.sibling, p.sibling)
        } else {
            (p.old, p.new)
        };
        let win = event.count * (old - new) > p.plan;
        let commit = if c.policy == Hindsight { win } else { decision };
        let monitor = monitor && (!c.selected_only || commit);
        let feedback = if monitor {
            p.old + p.new + if c.full_price { p.plan } else { 0 }
        } else {
            0
        };
        actions.push(commit);
        let usage = (demand(key & 2 != 0) + demand(key & 1 != 0)) * p.old;
        let plans = if commit { p.plan } else { 0 };
        let service = event.count * if commit { new } else { old };
        let net = event.count * old - plans - service - feedback - diagnostics;
        for slot in [t / PHASE, 3] {
            let s = &mut stats[slot];
            s.n += 1;
            s.invest += i64::from(commit);
            s.withdraw += i64::from(vote.is_none() && !matches!(c.policy, Hindsight | Probe));
            s.miss += i64::from(!commit && win);
            s.wrong += i64::from(commit && !win);
            s.probe += i64::from(probe);
            s.rejected += i64::from(probe && !commit);
            s.requests += i64::from(monitor);
            s.updates += updates;
            s.gross += net.max(0);
            s.loss += (-net).max(0);
            s.initial += p.common;
            s.prior += usage;
            s.service += service;
            s.plans += plans;
            s.feedback += feedback;
            s.diagnostic += diagnostics;
            s.baseline += p.common + usage + event.count * old;
        }
        if monitor && event.receipt {
            queue.push_back((t + c.lag, key, win));
        }
    }
    actions
}
fn main() {
    let p = Prices::read();
    let mut results = json!({"protocol":"INVENT-007/investment-1","streams":STREAMS,"decisions_per_stream":N,"price_source_sha256":"723222ed062ecb5ff56137ddc50e0688dc5667801f1ca23036340afc52ab2261"});
    for (lag, full_price, selected_only) in [
        (1, false, false),
        (4, false, false),
        (1, true, false),
        (4, true, false),
        (1, false, true),
    ] {
        for panel in PANELS {
            for policy in POLICIES {
                let config = Config {
                    policy,
                    lag,
                    full_price,
                    missing_pair: panel == MissingPair,
                    selected_only,
                };
                let mut scores = Default::default();
                for seed in 0..STREAMS {
                    run(&stream(panel, seed), p, config, &mut scores);
                }
                results[format!(
                    "lag{lag}-{}",
                    if selected_only {
                        "selected"
                    } else if full_price {
                        "full"
                    } else {
                        "calibrated"
                    }
                )][format!("{panel:?}")][format!("{policy:?}")] = json!({"phases":scores[..3].iter().map(Stats::value).collect::<Vec<_>>(),"all":scores[3].value()});
            }
        }
    }
    println!("{}", serde_json::to_string(&results).unwrap());
}

#[cfg(test)]
mod tests {
    use super::*;
    fn simulate(ev: &[Event], policy: Policy, lag: usize, full_price: bool) -> (Vec<bool>, Stats) {
        let mut stats = Default::default();
        let actions = run(
            ev,
            Prices::read(),
            Config {
                policy,
                lag,
                full_price,
                missing_pair: false,
                selected_only: false,
            },
            &mut stats,
        );
        stats[3].value();
        (actions, stats[3].clone())
    }
    fn event() -> Event {
        Event {
            key: 1,
            count: 4096,
            sibling: false,
            receipt: true,
            diagnostic_high: true,
        }
    }
    #[test]
    fn unseen_and_reversed() {
        let mut c = Cell::default();
        assert_eq!(c.predict(Adapt, None), None);
        c.observe(false);
        assert_eq!(c.predict(Adapt, Some(true)), None);
        c.observe(false);
        c.observe(false);
        assert_eq!(c.predict(Adapt, Some(true)), Some(false));
        assert_eq!(c.predict(Defer, Some(true)), None);
        assert_eq!(c.predict(Defer, None), Some(false));
        for _ in 0..3 {
            c.observe(true)
        }
        assert_eq!(c.predict(Defer, Some(true)), Some(true));
    }
    #[test]
    fn future_and_pending_labels_do_not_leak() {
        let x = [event(); 12];
        let mut y = x;
        for v in &mut y[3..] {
            v.count = 512;
        }
        let (a, _) = simulate(&x, Adapt, 4, false);
        let (b, _) = simulate(&y, Adapt, 4, false);
        assert_eq!(&a[..7], &b[..7]);
        assert!(a[7] && !b[7]);
        assert_eq!(
            simulate(&x, Static, 4, false).0,
            simulate(&y, Static, 4, false).0
        );
    }
    #[test]
    fn decision_uses_only_the_purchased_signal() {
        let expensive = event();
        let mut cheap = expensive;
        cheap.sibling = true;
        cheap.count = 512;
        for policy in [Probe, Adapt, Conditional, Static, Defer] {
            assert_eq!(
                simulate(&[expensive], policy, 1, false).0,
                simulate(&[cheap], policy, 1, false).0
            );
        }
        cheap.diagnostic_high = false;
        assert_eq!(simulate(&[cheap], Probe, 1, false).0, vec![false]);
        assert_eq!(simulate(&[cheap], Conditional, 1, false).0, vec![true]);
    }
    #[test]
    fn charge_missing_late_and_rejected() {
        let p = Prices::read();
        let mut e = event();
        e.receipt = false;
        e.diagnostic_high = false;
        let (_, stats) = simulate(&[event(), e], Adapt, 4, true);
        assert_eq!(
            (stats.requests, stats.updates, stats.feedback),
            (2, 0, 2 * (p.plan + p.old + p.new))
        );
        let (_, s) = simulate(&[e], Probe, 1, false);
        assert_eq!((s.rejected, s.diagnostic, s.plans), (1, 64 * p.old, 0));
    }
    #[test]
    fn baseline_and_bounds() {
        for panel in PANELS {
            let ev = stream(panel, 0);
            let (_, n) = simulate(&ev, Never, 1, false);
            let (_, ceiling) = simulate(&ev, Hindsight, 1, false);
            assert_eq!(n.total(), n.baseline);
            for policy in POLICIES {
                let (_, s) = simulate(&ev, policy, 1, false);
                assert_eq!(s.baseline, n.baseline);
                assert!(s.total() >= ceiling.total());
            }
        }
    }
    #[test]
    fn suspension_can_censor_future_updates() {
        let mut ev = [event(); 8];
        ev[0].count = 512;
        let mut stats = Default::default();
        let actions = run(
            &ev,
            Prices::read(),
            Config {
                policy: Adapt,
                lag: 1,
                full_price: false,
                missing_pair: false,
                selected_only: true,
            },
            &mut stats,
        );
        assert!(actions[0]);
        assert!(actions[1..].iter().all(|v| !*v));
        assert_eq!(
            (stats[3].requests, stats[3].updates, stats[3].miss),
            (1, 1, 7)
        );
    }
    #[test]
    fn panel_matching_and_recovery() {
        let ev = stream(Reversal, 1);
        let other = stream(Blackout, 1);
        assert!(ev.iter().zip(other).all(
            |(a, b)| (a.key, a.count, a.diagnostic_high) == (b.key, b.count, b.diagnostic_high)
        ));
        let mut stats = Default::default();
        run(
            &ev,
            Prices::read(),
            Config {
                policy: Adapt,
                lag: 1,
                full_price: false,
                missing_pair: false,
                selected_only: false,
            },
            &mut stats,
        );
        assert_eq!(stats[0].miss + stats[0].wrong, 0);
        for phase in &stats[1..3] {
            assert_eq!((phase.miss, phase.wrong, phase.withdraw), (6, 2, 8));
        }
    }
}
