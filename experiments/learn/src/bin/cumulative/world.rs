//! Finite colour transducers. The tutor's direct formulas do not use candidate execution.
use serde::Serialize;
use std::rc::Rc;

pub const STAGES: [&str; 8] = [
    "identify",
    "select",
    "compose",
    "reuse",
    "adapt",
    "recover",
    "conflict",
    "generalise",
];
pub const ROUTE: [usize; 8] = [0, 1, 2, 3, 3, 3, 4, 5];
const N: u8 = 8;
pub type Maps = [[u8; 16]; N as usize];

pub fn shuffle<T>(items: &mut [T], mut state: u64) {
    for i in (1..items.len()).rev() {
        state = state
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        items.swap(i, (state >> 32) as usize % (i + 1));
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub enum Rule {
    Map(u8),
    Select(u8, u8),
    Compose(u8, u8),
    Branch(u8, u8, u8),
    Fold(u8, u8, u8),
}

impl Rule {
    pub fn atoms(self) -> u16 {
        let bit = |x: u8| 1u16 << x;
        match self {
            Self::Map(a) => bit(a),
            Self::Select(a, b) | Self::Compose(a, b) | Self::Fold(a, b, _) => bit(a) | bit(b),
            Self::Branch(a, b, c) => bit(a) | bit(b) | bit(c),
        }
    }
    pub fn part(self) -> Option<Self> {
        match self {
            Self::Branch(a, b, _) | Self::Fold(a, b, _) => Some(Self::Compose(a, b)),
            _ => None,
        }
    }
}

pub fn catalogue(stage: usize, seed: u64) -> Vec<Rule> {
    let mut rules = vec![];
    for a in 0..N {
        if stage == 0 {
            rules.push(Rule::Map(a));
            continue;
        }
        for b in 0..N {
            match stage {
                1 => rules.push(Rule::Select(a, b)),
                2 | 6 => rules.push(Rule::Compose(a, b)),
                3..=5 => rules.extend((0..N).map(|c| Rule::Branch(a, b, c))),
                7 => rules.extend((0..4).map(|op| Rule::Fold(a, b, op))),
                _ => unreachable!(),
            }
        }
    }
    shuffle(&mut rules, seed);
    rules
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub enum Input {
    Tile(u8, bool),
    Fork(u8, u8),
    Left(u8, u8, u8),
    Right(u8, u8, u8),
    Balanced(u8, u8, u8, u8),
}

impl Input {
    fn fold(self, mut f: impl FnMut(u8, u8) -> u8) -> u8 {
        match self {
            Self::Fork(x, y) => f(x, y),
            Self::Left(x, y, z) => {
                let l = f(x, y);
                f(l, z)
            }
            Self::Right(x, y, z) => {
                let r = f(y, z);
                f(x, r)
            }
            Self::Balanced(x, y, z, w) => {
                let l = f(x, y);
                let r = f(z, w);
                f(l, r)
            }
            Self::Tile(..) => unreachable!(),
        }
    }
}

#[derive(Clone, Copy, Serialize)]
pub struct Lesson {
    pub input: Input,
    pub votes: [u8; 3],
    pub count: usize,
}

impl Lesson {
    pub fn label(self) -> u8 {
        let [a, b, c] = self.votes;
        if self.count == 1 || a == b || a == c {
            a
        } else {
            assert_eq!(b, c);
            b
        }
    }
}

// A prior composition is a callable immutable value. Both direct and inherited
// calls pay for every primitive executed, including nested folds.
pub struct Program {
    pub rule: Rule,
    pub stage: usize,
    pub parent: Option<Rc<Program>>,
}
#[derive(Default, Clone, Copy, Serialize, Debug, PartialEq)]
pub struct Work {
    pub primitives: usize,
    pub calls_to_prior: usize,
}
impl Program {
    pub fn run(&self, maps: &Maps, input: Input, work: &mut Work) -> u8 {
        if let Some(p) = &self.parent {
            if p.rule == self.rule {
                work.calls_to_prior += 1;
                return p.run(maps, input, work);
            }
        }
        let one = |a: u8, x: u8, w: &mut Work| {
            w.primitives += 1;
            maps[a as usize][x as usize]
        };
        let chain = |a: u8, b: u8, x: u8, w: &mut Work| {
            if let Some(p) = &self.parent {
                assert_eq!(p.rule, Rule::Compose(a, b));
                w.calls_to_prior += 1;
                p.run(maps, Input::Tile(x, false), w)
            } else {
                let inner = one(a, x, w);
                one(b, inner, w)
            }
        };
        if let Rule::Fold(a, b, op) = self.rule {
            return input.fold(|l, r| {
                work.primitives += 1;
                let x = match op {
                    0 => l ^ r,
                    1 => (l + r) % 16,
                    2 => (l + 2 * r) % 16,
                    3 => (2 * l + r) % 16,
                    _ => unreachable!(),
                };
                chain(a, b, x, work)
            });
        }
        let Input::Tile(x, flag) = input else {
            unreachable!()
        };
        match self.rule {
            Rule::Map(a) => one(a, x, work),
            Rule::Select(a, b) => one(if flag { b } else { a }, x, work),
            Rule::Compose(a, b) => chain(a, b, x, work),
            Rule::Branch(a, b, c) => {
                if flag {
                    one(c, x, work)
                } else {
                    chain(a, b, x, work)
                }
            }
            Rule::Fold(..) => unreachable!(),
        }
    }
}

pub struct World {
    pub maps: Maps,
    ids: [u8; 4],
    join: u8,
    colours: [u8; 16],
}

impl World {
    pub fn new(seed: u64, donor: bool) -> Self {
        let mut maps = [[0; 16]; N as usize];
        let mut colours = std::array::from_fn(|i| i as u8);
        for (i, row) in maps.iter_mut().enumerate() {
            *row = colours;
            shuffle(row, seed * 1000 + 10 + i as u64);
        }
        let mut ids: [u8; 8] = std::array::from_fn(|i| i as u8);
        shuffle(&mut ids, seed * 1000 + 200);
        shuffle(&mut colours, seed * 1000 + 300);
        Self {
            maps,
            ids: if donor {
                ids[4..].try_into().unwrap()
            } else {
                ids[..4].try_into().unwrap()
            },
            join: (seed % 4) as u8,
            colours,
        }
    }

    fn truth(&self, stage: usize, input: Input) -> u8 {
        let [a, b, c, d] = self.ids.map(|id| self.maps[id as usize]);
        if let Input::Tile(x, flag) = input {
            let i = x as usize;
            return match stage {
                0 => a[i],
                1 => {
                    if flag {
                        b[i]
                    } else {
                        a[i]
                    }
                }
                2 => b[a[i] as usize],
                3 | 5 => {
                    if flag {
                        c[i]
                    } else {
                        b[a[i] as usize]
                    }
                }
                4 => {
                    if flag {
                        d[i]
                    } else {
                        b[a[i] as usize]
                    }
                }
                6 => c[b[i] as usize],
                _ => unreachable!(),
            };
        }
        assert_eq!(stage, 7);
        let node = |l: u8, r: u8| {
            let idx = [l ^ r, l + r, l + 2 * r, 2 * l + r][self.join as usize] & 15;
            c[b[idx as usize] as usize]
        };
        match input {
            Input::Fork(x, y) => node(x, y),
            Input::Left(x, y, z) => node(node(x, y), z),
            Input::Right(x, y, z) => node(x, node(y, z)),
            Input::Balanced(x, y, z, w) => node(node(x, y), node(z, w)),
            _ => unreachable!(),
        }
    }

    pub fn teaching(&self, stage: usize) -> Vec<Lesson> {
        let inputs = if stage == 7 {
            (0..24)
                .map(|i| Input::Fork(self.colours[i % 16], self.colours[(i / 16 + 3 * i) % 16]))
                .collect::<Vec<_>>()
        } else {
            self.colours[..8]
                .iter()
                .flat_map(|&x| [Input::Tile(x, false), Input::Tile(x, true)])
                .collect()
        };
        inputs
            .into_iter()
            .enumerate()
            .map(|(i, input)| {
                let y = self.truth(stage, input);
                let mut votes = [y; 3];
                if stage == 6 {
                    votes[i % 3] = (y + 1) % 16;
                }
                Lesson {
                    input,
                    votes,
                    count: if stage == 6 { 3 } else { 1 },
                }
            })
            .collect()
    }

    pub fn held(&self, stage: usize) -> Vec<(Input, u8)> {
        let inputs = if stage == 7 {
            (0..16)
                .flat_map(|i| {
                    let [x, y, z, w] =
                        [i, 3 * i + 2, 7 * i + 1, 5 * i + 3].map(|j| self.colours[j % 16]);
                    [
                        Input::Left(x, y, z),
                        Input::Right(x, y, z),
                        Input::Balanced(x, y, z, w),
                    ]
                })
                .collect::<Vec<_>>()
        } else {
            self.colours[8..]
                .iter()
                .flat_map(|&x| [Input::Tile(x, false), Input::Tile(x, true)])
                .collect()
        };
        inputs
            .into_iter()
            .map(|x| (x, self.truth(stage, x)))
            .collect()
    }
}
