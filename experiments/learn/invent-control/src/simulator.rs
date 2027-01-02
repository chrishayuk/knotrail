//! Only the simulator can read tapes. No query of a skipped outcome in a rollout.
use learn_invent_control::*;
use serde::{Deserialize, Serialize};
#[derive(Deserialize)]
#[serde(transparent)]
pub struct Tape(Vec<u8>);
#[derive(Default, Serialize, Clone, Copy, Debug, PartialEq, Eq)]
pub struct Score {
    pub net: i64,
    pub recovered: i64,
    pub acquired: i64,
    pub audits: i64,
    pub uses: i64,
    pub lessons: i64,
    pub failures: i64,
    pub verified: i64,
}
impl Score {
    pub fn add(&mut self, b: Score) {
        self.net += b.net;
        self.recovered += b.recovered;
        self.acquired += b.acquired;
        self.audits += b.audits;
        self.uses += b.uses;
        self.lessons += b.lessons;
        self.failures += b.failures;
        self.verified += b.verified;
    }
}
pub struct Receipt {
    pub score: Score,
    pub seen: Vec<bool>,
}
impl Tape {
    pub fn play(&self, p: Policy, budget: usize, flip: bool) -> Receipt {
        let h = self.0.len();
        assert!([48, 64, 80].contains(&h) && (2..=4).contains(&budget));
        let mut seen = vec![false; h];
        let mut m = Score::default();
        let mut active = false;
        let mut child = [None; 2];
        let mut i = 0;
        let mut next = p[0] * h / 64;
        for (t, observed) in seen.iter_mut().enumerate() {
            if t == next && m.audits < budget as i64 {
                *observed = true;
                let ok = self.0[t] == 1;
                m.audits += 1;
                m.net -= 1;
                active = ok;
                i = i * 2 + 1 + ok as usize;
                // Fourth audit in the transfer arm is a supplied midpoint extension.
                next = if i < 7 {
                    p[i] * h / 64
                } else {
                    t + (h - t) / 2
                };
            } else if active {
                *observed = true;
                active = self.0[t] == 1;
                m.uses += 1;
                if active {
                    m.net += 4;
                    m.lessons += 1;
                    child[t % 2] = Some((t % 2 == 1) ^ flip);
                } else {
                    m.net -= 8;
                    m.failures += 1
                }
            }
        }
        assert_eq!(m.audits, budget as i64);
        m.recovered = i64::from(m.lessons > 0);
        if child.iter().all(Option::is_some) {
            m.acquired = 1;
            for (x, y) in child.into_iter().enumerate() {
                m.verified += i64::from(y == Some((x == 1) ^ flip));
            }
        }
        Receipt { score: m, seen }
    }
    pub fn check(&self, t: usize) -> u8 {
        assert_eq!(self.0.len(), 64);
        self.0[t]
    }
}
