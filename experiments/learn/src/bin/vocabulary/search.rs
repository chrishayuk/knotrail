//! No access to the world. Discovery sees only depth, stage and membership answers.
use super::{Counts, Policy, Probe, Triple, GROUPS, OPEN, RADIX};

const fn questions() -> [u64; 6] {
    let mut q = [0; 6];
    let mut i = 0;
    while i < RADIX {
        let mut bit = 0;
        while bit < 6 {
            if i & (1 << bit) != 0 {
                q[bit] |= 1 << i;
            }
            bit += 1;
        }
        i += 1;
    }
    q
}
pub const SPLIT: [u64; 6] = questions();

#[inline]
fn read<const SLOT: usize>(ask: &mut impl FnMut(Probe) -> bool, start: usize, end: usize) -> u8 {
    let mut answer = 0;
    for (bit, &mask) in SPLIT.iter().enumerate().take(end).skip(start) {
        let mut offer = OPEN;
        offer[SLOT] = mask;
        answer |= (ask(offer) as u8) << bit;
    }
    answer
}

#[derive(Default, Clone, Copy)]
struct Entry {
    key: u16,
    value: Triple,
}

pub struct Memory {
    policy: Policy,
    records: Vec<Entry>,
    ab: Vec<Option<u8>>,
    bc: Vec<Option<u8>>,
}

impl Memory {
    pub fn new(policy: Policy) -> Self {
        use Policy::*;
        let capacity = match policy {
            Fresh | Fixed => 0,
            Bounded(n) => n,
            Prefix(bits) => GROUPS << bits,
            _ => GROUPS * RADIX,
        };
        let projections = if matches!(policy, Alternate(_)) {
            GROUPS * RADIX
        } else {
            0
        };
        Self {
            policy,
            records: vec![Entry::default(); capacity],
            ab: vec![None; projections],
            bc: vec![None; projections],
        }
    }

    pub fn bytes(&self) -> usize {
        self.records.capacity() * size_of::<Entry>()
            + (self.ab.capacity() + self.bc.capacity()) * size_of::<Option<u8>>()
    }

    fn proposal(
        &self,
        stage: usize,
        g: usize,
        a: u8,
        bits: usize,
        work: &mut Counts,
    ) -> Option<Triple> {
        use Policy::*;
        let key = g * RADIX + a as usize;
        match self.policy {
            Fresh | Passive => return None,
            Fixed => return Some([a; 3]),
            Withhold(n) | Alternate(n) if stage.is_multiple_of(n) => {
                work.closed += 1;
                if self.ab.is_empty() {
                    return None;
                }
                work.lookups += 1;
                let b = self.ab[key]?;
                work.lookups += 1;
                let c = self.bc[g * RADIX + b as usize]?;
                work.recomposed += 1;
                return Some([a, b, c]);
            }
            _ => {}
        }
        let index = match self.policy {
            Shuffled => g * RADIX + (a as usize + 31) % RADIX,
            Prefix(_) => (g << bits) + a as usize,
            Bounded(n) => bucket(key, n),
            _ => key,
        };
        work.lookups += 1;
        let entry = self.records[index];
        if entry.key == 0 || (matches!(self.policy, Bounded(_)) && entry.key != key as u16 + 1) {
            return None;
        }
        let mut t = entry.value;
        if self.policy == Shuffled {
            t[0] = a;
        }
        Some(t)
    }

    fn update(&mut self, g: usize, t: Triple, work: &mut Counts) {
        if self.records.is_empty() {
            return;
        }
        let [a, b, c] = t;
        let key = g * RADIX + a as usize;
        let index = match self.policy {
            Policy::Prefix(k) => (g << k) + (a as usize & ((1 << k) - 1)),
            Policy::Bounded(n) => bucket(key, n),
            _ => key,
        };
        let entry = &mut self.records[index];
        if entry.key != 0 && entry.value != t {
            work.replaced += 1;
        }
        *entry = Entry {
            key: key as u16 + 1,
            value: t,
        };
        work.writes += 1;
        if !self.ab.is_empty() {
            self.ab[key] = Some(b);
            self.bc[g * RADIX + b as usize] = Some(c);
            work.writes += 2;
        }
    }

    fn solve(
        &self,
        stage: usize,
        g: usize,
        mut ask: impl FnMut(Probe) -> bool,
        work: &mut Counts,
    ) -> Triple {
        let k = match self.policy {
            Policy::Prefix(bits) => bits,
            _ => 6,
        };
        let a = read::<0>(&mut ask, 0, k);
        if let Some(t) = self.proposal(stage, g, a, k, work) {
            work.offered += 1;
            if self.policy == Policy::Trust {
                return t;
            }
            if self.policy == Policy::Separate {
                let mut result = t;
                for s in [1, 2] {
                    let mut offer = OPEN;
                    offer[s] = 1 << t[s];
                    work.checks += 1;
                    if !ask(offer) {
                        work.rejected += 1;
                        result[s] = if s == 1 {
                            read::<1>(&mut ask, 0, 6)
                        } else {
                            read::<2>(&mut ask, 0, 6)
                        };
                    }
                }
                return result;
            }
            work.checks += 1;
            if ask(t.map(|v| 1 << v)) {
                return t;
            }
            work.rejected += 1;
        }
        [
            a | read::<0>(&mut ask, k, 6),
            read::<1>(&mut ask, 0, 6),
            read::<2>(&mut ask, 0, 6),
        ]
    }

    pub fn discover(
        &mut self,
        stage: usize,
        depth: usize,
        mut teacher: impl FnMut(usize, Probe) -> bool,
        work: &mut Counts,
    ) -> [Triple; GROUPS] {
        let mut program = [[0; 3]; GROUPS];
        for (g, t) in program[..depth].iter_mut().enumerate() {
            let mut questions = 0;
            let ask = |offer| {
                questions += 1;
                teacher(g, offer)
            };
            *t = if self.policy == Policy::Fresh {
                let mut ask = ask;
                [
                    read::<0>(&mut ask, 0, 6),
                    read::<1>(&mut ask, 0, 6),
                    read::<2>(&mut ask, 0, 6),
                ]
            } else {
                let t = self.solve(stage, g, ask, work);
                self.update(g, t, work);
                t
            };
            work.labels += questions;
        }
        program
    }
}

fn bucket(key: usize, n: usize) -> usize {
    if n == GROUPS * RADIX {
        key
    } else {
        (GROUPS * (key % RADIX) + key / RADIX) % n
    }
}

impl Memory {
    pub fn packed(
        &mut self,
        depth: usize,
        all: impl Fn(usize) -> Triple,
        anchor: impl Fn(usize) -> u8,
        rest: impl Fn(usize) -> [u8; 2],
        verify: impl Fn(usize, Probe) -> bool,
        work: &mut Counts,
    ) -> [Triple; GROUPS] {
        let mut program = [[0; 3]; GROUPS];
        if self.policy == Policy::Fresh {
            for (g, t) in program[..depth].iter_mut().enumerate() {
                *t = all(g);
            }
            work.labels += 18 * depth as u64;
            return program;
        }
        assert_eq!(self.policy, Policy::Joint);
        for (g, t) in program[..depth].iter_mut().enumerate() {
            let a = anchor(g);
            work.labels += 6;
            let guess = self.proposal(1, g, a, 6, work);
            *t = if let Some(triple) = guess.filter(|triple| {
                work.labels += 1;
                work.offered += 1;
                work.checks += 1;
                let ok = verify(g, triple.map(|v| 1 << v));
                work.rejected += u64::from(!ok);
                ok
            }) {
                triple
            } else {
                work.labels += 12;
                let [b, c] = rest(g);
                [a, b, c]
            };
            self.update(g, *t, work);
        }
        program
    }
}
