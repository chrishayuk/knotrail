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
