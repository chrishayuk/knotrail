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
