use super::world::{shuffle, Input, Lesson, Maps, Program, Rule, Work, World};
type Key = Rule;
pub struct Lab {
    pub seed: u64,
    pub maps: Maps,
    pub ids: [u8; 8],
    colours: [u8; 16],
}

impl Lab {
    pub fn new(seed: u64) -> Self {
        let mut ids = std::array::from_fn(|i| i as u8);
        let mut colours = std::array::from_fn(|i| i as u8);
        shuffle(&mut ids, seed * 1000 + 701);
        shuffle(&mut colours, seed * 1000 + 702);
        Self {
            seed,
            ids,
            colours,
            maps: World::new(seed, false).maps,
        }
    }

    // Target formulas are independent of the program interpreter.
    pub fn panel(&self, key: Key, held: bool) -> Vec<Lesson> {
        let apply = |id: u8, x: u8| self.maps[id as usize][x as usize];
        let start = if held { 8 } else { 0 };
        self.colours[start..start + 8]
            .iter()
            .flat_map(|&x| {
                [false, true].map(|flag| {
                    let y = match key {
                        Rule::Compose(a, b) => apply(b, apply(a, x)),
                        Rule::Branch(a, b, c) => {
                            if flag {
                                apply(c, x)
                            } else {
                                apply(b, apply(a, x))
                            }
                        }
                        Rule::Select(a, b) => apply(if flag { b } else { a }, x),
                        _ => unreachable!(),
                    };
                    Lesson {
                        input: Input::Tile(x, flag),
                        votes: [y; 3],
                        count: 1,
                    }
                })
            })
            .collect()
    }

    pub fn hits(&self, key: Key, p: Option<&Program>, work: &mut Work) -> usize {
        self.panel(key, true)
            .iter()
            .filter(|l| p.is_some_and(|f| f.run(&self.maps, l.input, work) == l.label()))
            .count()
    }

    pub fn schedule(&self, donor: bool) -> Vec<Key> {
        self.curriculum(donor, self.seed)
    }
    pub fn curriculum(&self, donor: bool, seed: u64) -> Vec<Key> {
        let offset = if donor { 4 } else { 0 };
        let family = &self.ids[offset..offset + 4];
        let mut pairs = vec![];
        for &a in family {
            for &b in family {
                if a != b {
                    pairs.push((a, b));
                }
            }
        }
        shuffle(&mut pairs, seed * 1000 + 703);
        let mut out = vec![];
        for (i, &(a, b)) in pairs.iter().take(10).enumerate() {
            let mut third = self.ids;
            shuffle(&mut third, seed * 1000 + 704 + i as u64);
            out.push(Rule::Compose(a, b));
            for c in third {
                out.push(Rule::Branch(a, b, c));
            }
            out.push(Rule::Branch(a, b, third[0]));
        }
        out
    }
}
