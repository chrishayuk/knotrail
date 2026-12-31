//! Teacher and independent exact qualification. No target or map in the discovery API.
use super::{Family, Probe, Triple, GROUPS, OPEN, RADIX};
use std::collections::HashSet;

struct Random(u64);
impl Random {
    fn pick(&mut self, n: usize) -> usize {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (((self.0 >> 32) * n as u64) >> 32) as usize
    }

    fn permutation(&mut self) -> [u8; RADIX] {
        let mut order = std::array::from_fn(|i| i as u8);
        for i in (1..RADIX).rev() {
            order.swap(i, self.pick(i + 1));
        }
        order
    }
}

#[derive(Clone, Copy, Hash, PartialEq, Eq)]
pub struct Program {
    requirements: [Triple; GROUPS],
    pub depth: usize,
}

pub fn tasks(seed: u64, family: Family) -> Vec<Program> {
    let mut rng = Random(seed);
    let mut seen = HashSet::new();
    let mut result = Vec::new();
    let epochs = if family == Family::Drift { 5 } else { 1 };
    for _ in 0..epochs {
        let maps: [_; GROUPS] = std::array::from_fn(|_| [rng.permutation(), rng.permutation()]);
        for _ in 0..1000 / epochs {
            let depth = 2 + result.len() % 4;
            loop {
                let mut requirements = [[0; 3]; GROUPS];
                for (g, t) in requirements[..depth].iter_mut().enumerate() {
                    let a = rng.pick(RADIX);
                    *t = match family {
                        Family::Independent => {
                            [a as u8, rng.pick(RADIX) as u8, rng.pick(RADIX) as u8]
                        }
                        _ => [a as u8, maps[g][0][a], maps[g][1][a]],
                    };
                }
                let task = Program {
                    requirements,
                    depth,
                };
                if seen.insert(task) {
                    result.push(task);
                    break;
                }
            }
        }
    }
    assert_eq!(seen.len(), 1000);
    result
}

fn accepts(need: Triple, offer: Probe) -> bool {
    (0..3).all(|s| offer[s] & (1 << need[s]) != 0)
}

impl Program {
    fn run(&self, item: &[Probe; GROUPS]) -> bool {
        (0..self.depth).all(|g| accepts(self.requirements[g], item[g]))
    }

    #[inline(never)]
    pub fn ask<const DENSE: bool>(&self, g: usize, offer: Probe) -> bool {
        assert!(g < self.depth);
        if DENSE {
            let mut item = [OPEN; GROUPS];
            item[g] = offer;
            self.run(&item)
        } else {
            accepts(self.requirements[g], offer)
        }
    }

    pub fn qualify(&self, candidate: &[Triple; GROUPS]) -> bool {
        let mut item = candidate.map(|t| t.map(|v| 1 << v));
        assert!(self.run(&[OPEN; GROUPS]));
        let positive = self.run(&item);
        assert_eq!(
            positive,
            self.requirements[..self.depth] == candidate[..self.depth]
        );
        for g in 0..self.depth {
            for s in 0..3 {
                item[g][s] = !item[g][s];
                assert!(!self.run(&item) || !positive);
                item[g][s] = !item[g][s];
            }
        }
        positive
    }
}

/// Compile a fixed battery of independent membership questions. No task data here.
pub struct Battery([u8; RADIX]);

impl Battery {
    #[inline(never)]
    pub fn compile(masks: &[u64; 6]) -> Self {
        Self(std::array::from_fn(|v| {
            masks.iter().enumerate().fold(0, |answers, (i, mask)| {
                answers | (((mask >> v) & 1) as u8) << i
            })
        }))
    }

    #[inline(never)]
    pub fn ask<const START: usize, const N: usize>(&self, task: &Program, g: usize) -> [u8; N] {
        assert!(g < task.depth);
        std::array::from_fn(|i| self.0[task.requirements[g][START + i] as usize])
    }
}

#[test]
fn battery_respects_arbitrary_question_order() {
    let masks = [1, 5, 0, u64::MAX, 1 << 63, 17];
    let questions = Battery::compile(&masks);
    for task in tasks(5, Family::Independent) {
        for g in 0..task.depth {
            for (s, answers) in questions.ask::<0, 3>(&task, g).into_iter().enumerate() {
                for (bit, mask) in masks.iter().enumerate() {
                    let mut offer = OPEN;
                    offer[s] = *mask;
                    assert_eq!(task.ask::<true>(g, offer), answers & (1 << bit) != 0);
                }
            }
        }
    }
}
