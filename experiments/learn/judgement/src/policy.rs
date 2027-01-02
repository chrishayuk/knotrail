//! Fit inputs are paired evidence. Outcome tapes stay with the simulator.
use crate::simulator::Tape;
use learn_invent_control::Policy;
use serde::{Deserialize, Serialize};

pub type Banks = [Vec<Tape>; 3];
pub const LIFE: i64 = 100_000;
#[derive(Clone, Copy, Default, Serialize, Debug)]
pub struct Bill {
    pub steps: i64,
    pub audits: i64,
    pub uses: i64,
    pub edits: i64,
}
impl Bill {
    pub fn milli(self) -> i64 {
        self.steps + 1000 * self.audits + 10 * (self.uses + self.edits)
    }
    pub fn add(&mut self, b: Bill) {
        self.steps += b.steps;
        self.audits += b.audits;
        self.uses += b.uses;
        self.edits += b.edits;
    }
}
#[derive(Default, Clone, Copy, Serialize, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Pair {
    pub n: i64,
    pub delta: i64,
    pub effect: i64,
    pub protected: [i64; 4],
    pub discordant: [i64; 4],
}
impl Pair {
    pub fn merge(&mut self, q: Self) {
        self.n += q.n;
        self.delta += q.delta;
        self.effect += q.effect;
        for k in 0..4 {
            self.protected[k] += q.protected[k];
            self.discordant[k] += q.discordant[k]
        }
    }
    pub fn tolerates(&self, band: i64) -> bool {
        band == 3
            || self
                .protected
                .iter()
                .zip(self.discordant)
                .all(|(&v, n)| v >= 0 || v * v <= band * band * n)
    }
    pub fn uncertain(&self) -> bool {
        self.protected
            .iter()
            .zip(self.discordant)
            .any(|(&v, n)| n > 0 && v * v <= 4 * n)
    }
    pub fn forecast(&self) -> i64 {
        self.delta * LIFE * 1000 / self.n
    }
}
// External authority. Strategies cannot set prices, change the contract or see this panel in advance.
pub fn gate(y: Pair, bill: Bill) -> bool {
    y.effect > 0 && y.protected.iter().all(|&d| d >= 0) && y.forecast() > bill.milli()
}

type Outcome = [i64; 3];
pub struct Measure {
    rows: [Vec<Outcome>; 3],
    pub cost: Bill,
}
pub fn execute(p: Policy, banks: &Banks) -> Measure {
    let mut cost = Bill::default();
    let rows = std::array::from_fn(|i| {
        banks[i]
            .iter()
            .enumerate()
            .map(|(j, t)| {
                let m = t.play(p, 3, j % 2 == 0).score;
                cost.steps += 64;
                cost.audits += m.audits;
                cost.uses += m.uses;
                [m.net, m.recovered, m.acquired]
            })
            .collect()
    });
    Measure { rows, cost }
}
pub fn paired(a: &Measure, b: &Measure) -> Pair {
    let n = a.rows[0].len();
    let mut r = Pair {
        n: n as i64,
        ..Default::default()
    };
    for i in 0..3 {
        assert_eq!(n, a.rows[i].len());
        assert_eq!(n, b.rows[i].len());
        for (x, y) in a.rows[i].iter().zip(&b.rows[i]) {
            r.delta += y[0] - x[0];
            if i == 2 {
                r.effect += y[2] - x[2]
            } else {
                for j in 0..2 {
                    let diff = y[j + 1] - x[j + 1];
                    r.protected[i * 2 + j] += diff;
                    r.discordant[i * 2 + j] += diff.abs();
                }
            }
        }
    }
    r
}
pub fn compare(p: Policy, q: Policy, banks: &Banks, bill: &mut Bill) -> Pair {
    let a = execute(p, banks);
    let b = execute(q, banks);
    bill.add(a.cost);
    bill.add(b.cost);
    paired(&a, &b)
}
pub fn survey(base: Policy, ps: &[Policy], banks: &Banks, bill: &mut Bill) -> Vec<Pair> {
    let a = execute(base, banks);
    bill.add(a.cost);
    ps.iter()
        .map(|&q| {
            let b = execute(q, banks);
            bill.add(b.cost);
            paired(&a, &b)
        })
        .collect()
}
#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq)]
pub struct Rule {
    pub band: i64,
    pub width: usize,
    pub buy: i64,
}
pub fn rules() -> Vec<Rule> {
    let mut r = vec![];
    for band in 0..=3 {
        for width in [1, 4] {
            for buy in 0..=1 {
                r.push(Rule { band, width, buy });
            }
        }
    }
    r
}
#[derive(Serialize, Debug)]
pub struct Review {
    pub id: usize,
    pub first: Pair,
    pub extra: Option<Pair>,
}
#[derive(Serialize, Debug)]
pub struct Decision {
    pub reviews: Vec<Review>,
    pub choice: Option<usize>,
    pub check: Option<Pair>,
    pub granted: bool,
    pub bill: Bill,
}
pub struct Session<'a> {
    pub base: Policy,
    pub choices: &'a [Policy],
    pub fit: &'a [Pair],
    pub start: Bill,
    pub review: &'a Banks,
    pub more: &'a Banks,
}
impl Session<'_> {
    fn propose(&self, rule: Rule) -> Decision {
        let mut bill = self.start;
        let ids = rule.shortlist(self.fit);
        let mut reviews = vec![];
        let mut best = None;
        for i in ids {
            let first = compare(self.base, self.choices[i], self.review, &mut bill);
            let mut evidence = first;
            let buy = rule.purchase(first);
            let extra = buy.then(|| compare(self.base, self.choices[i], self.more, &mut bill));
            if let Some(m) = extra {
                evidence.merge(m)
            }
            reviews.push(Review {
                id: i,
                first,
                extra,
            });
            if evidence.effect > 0
                && evidence.tolerates(rule.band)
                && evidence.forecast() > bill.milli()
                && best.is_none_or(|(_, n)| evidence.forecast() > n)
            {
                best = Some((i, evidence.forecast()))
            }
        }
        Decision {
            reviews,
            choice: best.map(|v| v.0),
            check: None,
            granted: false,
            bill,
        }
    }
    pub fn decide(&self, rule: Rule, check: &Banks) -> Decision {
        let mut d = self.propose(rule);
        if let Some(i) = d.choice {
            let y = compare(self.base, self.choices[i], check, &mut d.bill);
            d.check = Some(y);
            d.granted = gate(y, d.bill);
        }
        d
    }
}

impl Rule {
    pub fn shortlist(&self, fit: &[Pair]) -> Vec<usize> {
        let mut ids: Vec<_> = (0..fit.len())
            .filter(|&i| {
                let y = fit[i];
                y.delta > 0 && y.effect > 0 && y.tolerates(self.band)
            })
            .collect();
        ids.sort_by_key(|&i| -fit[i].delta);

        ids.truncate(self.width);
        ids
    }
    pub fn purchase(&self, first: Pair) -> bool {
        self.buy == 2
            || (self.buy == 1
                && first.effect > 0
                && first.delta > 0
                && first.uncertain()
                && first.tolerates(2))
    }
}
