//! Bounded last-stage edits. The alphabet contains no tape or bank identifier.
use learn_invent_control::Policy;
use serde::Serialize;
use serde_json::{json, Value};
use std::collections::BTreeMap;
#[derive(Clone, Copy, Debug, Default, Eq, Ord, PartialEq, PartialOrd)]
struct Run {
    branch: usize,
    live: bool,
    learned: u8,
    paid: u8,
}
pub type Rule = [usize; 2];
pub const TESTS: [&str; 12] = [
    "Never",
    "Always",
    "FirstWeak",
    "FirstStrong",
    "SecondWeak",
    "SecondStrong",
    "EvenAbsent",
    "EvenPresent",
    "OddAbsent",
    "OddPresent",
    "Inactive",
    "Active",
];
fn test(n: usize, s: Run) -> bool {
    let k = s.branch - 3;
    if n < 2 {
        return n == 1;
    }
    let flags = [
        k & 2 != 0,
        k & 1 != 0,
        s.learned & 1 != 0,
        s.learned & 2 != 0,
        s.live,
    ];
    flags[n / 2 - 1] == (n % 2 == 1)
}
#[derive(Clone, Copy)]
pub struct Task {
    pub base: Policy,
    pub change: Policy,
    pub cap: u8,
    pub swap: bool,
}
impl Task {
    fn step(&self, mut s: Run, t: usize, bit: bool, r: Rule) -> (Run, bool) {
        let i = s.branch;
        let read = if i < 3 {
            if self.base[i] == t {
                s.branch = i * 2 + 1 + usize::from(bit);
                true
            } else {
                false
            }
        } else {
            let (a, b) = (self.base[i], self.change[i]);
            if a == b {
                t == a
            } else {
                (a == t && test(r[usize::from(self.swap)], s))
                    || (b == t && test(r[usize::from(!self.swap)], s))
            }
        };
        let used = !read && s.live && bit;
        if read {
            s.paid += 1
        }
        if read || s.live {
            s.live = bit
        }
        if used {
            s.learned |= 1 << (t % 2)
        }
        (s, used)
    }
    fn reference(&self) -> Rule {
        if self.swap {
            [0, 1]
        } else {
            [1, 0]
        }
    }
    fn pulse(&self) -> u64 {
        7 << self.change[3]
    }
    pub fn example(&self, r: Rule, x: u64, work: &mut usize) -> bool {
        let (mut a, mut b) = (Run::default(), Run::default());
        for t in 0..64 {
            *work += 1;
            let v = x & (1 << t) != 0;
            let (na, u) = self.step(a, t, v, self.reference());
            let (nb, w) = self.step(b, t, v, r);
            if (u && !w) || nb.paid > self.cap {
                return false;
            }
            (a, b) = (na, nb);
        }
        (x != self.pulse() || b.learned == 3) && a.learned & !b.learned == 0
    }
    fn challenge(&self, r: Rule, count: &mut usize) -> Option<u64> {
        let mut states = BTreeMap::from([((Run::default(), Run::default()), 0u64)]);
        for t in 0..64 {
            let mut next = BTreeMap::new();
            for ((a, b), bits) in states {
                for v in [false, true] {
                    *count += 1;
                    let (na, old) = self.step(a, t, v, self.reference());
                    let (nb, new) = self.step(b, t, v, r);
                    let tape = bits | ((v as u64) << t);
                    if old && !new
                        || nb.paid > self.cap
                        || (t == 63 && na.learned & !nb.learned != 0)
                    {
                        return Some(tape);
                    }
                    next.entry((na, nb)).or_insert(tape);
                }
            }
            states = next;
        }
        None
    }
    pub fn fit(&self, remember: Option<Rule>, cegis: bool, only: bool) -> Trial {
        assert_eq!(self.base[..3], self.change[..3]);
        let mut result = Trial::default();
        let mut examples = vec![self.pulse()];
        let all = (0..TESTS.len()).flat_map(|i| (0..TESTS.len()).map(move |j| [i, j]));
        for r in remember
            .into_iter()
            .chain(all.filter(|x| !only && Some(*x) != remember))
        {
            result.proposed += 1;
            if !examples
                .iter()
                .all(|&x| self.example(r, x, &mut result.ticks))
            {
                continue;
            }
            result.verifications += 1;
            if let Some(x) = self.challenge(r, &mut result.transitions) {
                assert!(!self.example(r, x, &mut result.ticks));
                result.refuted.push((r, x));
                if cegis {
                    examples.push(x)
                }
            } else {
                result.solution = Some(r);
                break;
            }
        }
        result
    }
    pub fn compare(self, rule: Rule) -> Value {
        let mut bound = rule;
        if self.swap {
            bound.reverse()
        }
        let fresh = self.fit(None, true, false);
        let inherited = self.fit(Some(bound), true, true);
        let local = if self.swap { [10, 1] } else { [1, 10] };
        json!({"base":self.base,"change":self.change,"swapped":self.swap,"cap":self.cap,
        "cegis":fresh,"enumeration":self.fit(None,false,false),"raw_order":self.fit(Some(rule),true,false),
        "role_order":self.fit(Some(bound),true,false),"inherited":inherited,
        "fast_fresh":self.fit(Some(local),true,true)})
    }
}
#[derive(Default, Serialize)]
pub struct Trial {
    pub proposed: usize,
    pub ticks: usize,
    pub verifications: usize,
    pub transitions: usize,
    pub refuted: Vec<(Rule, u64)>,
    pub solution: Option<Rule>,
}

#[cfg(test)]
mod tests {
    use super::*;
    fn source() -> Task {
        Task {
            base: [28, 32, 40, 36, 48, 44, 52],
            change: [28, 32, 40, 52, 48, 44, 56],
            cap: 4,
            swap: false,
        }
    }
    #[test]
    fn counterexamples_replay() {
        let t = source();
        let fit = t.fit(None, true, false);
        assert_eq!(fit.solution, Some([1, 6]));
        for (bad, bits) in fit.refuted {
            assert!(!t.example(bad, bits, &mut 0));
            assert!(t.example([1, 6], bits, &mut 0));
        }
    }
    #[test]
    fn tighter_contract_exhausts_grammar() {
        let t = Task { cap: 3, ..source() };
        let fit = t.fit(None, true, false);
        assert_eq!(fit.proposed, TESTS.len().pow(2));
        assert_eq!(fit.solution, None)
    }
    #[test]
    fn port_renaming() {
        let t = Task {
            swap: true,
            ..source()
        };
        assert!(t.challenge([6, 1], &mut 0).is_none());
        assert!(t.challenge([1, 6], &mut 0).is_some());
    }
    #[test]
    fn adjacent_reconsiders() {
        let mut t = source();
        t.change[3] = 37;
        assert_eq!(t.challenge([1, 6], &mut 0), Some(3 << 36));
        assert_eq!(t.fit(Some([1, 6]), true, false).solution, Some([1, 10]))
    }
}
