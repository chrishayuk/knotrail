//! Disposable indexes over promotion order. The library owns every program.
use super::search::{evaluate, Acquisition, Arm, Cost, Library, CAP};
use super::world::{catalogue, shuffle, Lesson, Maps, Program, Rule};
use knotrail::postings::Postings;
use std::{cmp::Reverse, rc::Rc};

fn family(r: Rule) -> usize {
    match r {
        Rule::Map(_) => 0,
        Rule::Select(..) => 1,
        Rule::Compose(..) => 2,
        Rule::Branch(..) => 3,
        Rule::Fold(..) => 4,
    }
}

// Disjoint ranges in the finite grammar, with zero reserved for a missing position.
fn key(r: Rule) -> usize {
    let pair = |a: u8, b: u8| 8 * a as usize + b as usize;
    match r {
        Rule::Map(a) => a as usize,
        Rule::Select(a, b) => 8 + pair(a, b),
        Rule::Compose(a, b) => 72 + pair(a, b),
        Rule::Branch(a, b, c) => 136 + 8 * pair(a, b) + c as usize,
        Rule::Fold(a, b, c) => 648 + 4 * pair(a, b) + c as usize,
    }
}

pub trait Table: Default {
    fn insert(&mut self, r: Rule, pos: usize);
    fn latest(&self, r: Rule) -> usize;
}
pub struct Dense([usize; 904]);
impl Default for Dense {
    fn default() -> Self {
        Self([0; 904])
    }
}
impl Table for Dense {
    fn insert(&mut self, r: Rule, pos: usize) {
        self.0[key(r)] = pos
    }
    fn latest(&self, r: Rule) -> usize {
        self.0[key(r)]
    }
}
pub type Core = Postings<usize, Reverse<usize>>;
impl Table for Core {
    fn insert(&mut self, r: Rule, pos: usize) {
        self.insert(key(r), Reverse(pos));
    }
    fn latest(&self, r: Rule) -> usize {
        self.bucket(&key(r))
            .and_then(|b| b.owners().next())
            .map_or(0, |p| p.0)
    }
}

#[derive(Default)]
pub struct Index<T> {
    table: T,
    known: u16,
    recent: [Vec<Rule>; 5],
    pub bank: Library,
}
impl<T: Table> Index<T> {
    pub fn push(&mut self, p: Rc<Program>) {
        let r = p.rule;
        let queue = &mut self.recent[family(r)];
        if self.table.latest(r) > 0 {
            queue.retain(|x| *x != r);
        }
        queue.push(r);
        self.known |= r.atoms();
        self.bank.push(p);
        self.table.insert(r, self.bank.len());
    }
    fn component(&self, r: Rule) -> usize {
        r.part().map_or(0, |part| self.table.latest(part))
    }
    pub fn build(&self, r: Rule, stage: usize) -> Program {
        // The last compatible offer wins even when it is a component and an
        // older exact version exists. The original uses reverse iteration.
        let pos = self.table.latest(r).max(self.component(r));
        Program {
            stage,
            rule: r,
            parent: pos.checked_sub(1).map(|j| self.bank[j].clone()),
        }
    }

    // Each catalogue is a permutation of all rules of one family. Emit known
    // rules directly in reverse arrival order. Within each remaining tier
    // there are only four possible counts of unfamiliar atoms. Preserve ties.
    pub fn order(&self, mut rules: Vec<Rule>, arm: Arm, seed: u64, limit: usize) -> Vec<Rule> {
        if self.bank.is_empty() {
            rules.truncate(limit);
            return rules;
        }
        let priority = |r: Rule| {
            (
                Reverse(self.table.latest(r)),
                Reverse(self.component(r) > 0),
                (r.atoms() & !self.known).count_ones(),
            )
        };
        if arm == Arm::Shuffled {
            let mut scores: Vec<_> = rules.iter().copied().map(priority).collect();
            shuffle(&mut scores, seed + 7919);
            let mut pairs: Vec<_> = scores.into_iter().zip(rules).collect();
            pairs.sort_by_key(|(k, _)| *k);
            return pairs.into_iter().take(limit).map(|(_, r)| r).collect();
        }
        let mut out = Vec::with_capacity(limit);
        out.extend(
            self.recent[family(rules[0])]
                .iter()
                .rev()
                .take(limit)
                .copied(),
        );
        if out.len() == limit {
            return out;
        }
        let need = limit - out.len();
        let mut bins: [Vec<Rule>; 8] = Default::default();
        for r in rules {
            let (Reverse(seen), Reverse(linked), novel) = priority(r);
            if seen == 0 {
                let bin = &mut bins[4 * usize::from(!linked) + novel as usize];
                if bin.len() < need {
                    bin.push(r);
                }
            }
        }
        for bin in bins {
            out.extend(bin.into_iter().take(limit - out.len()));
            if out.len() == limit {
                break;
            }
        }
        out
    }
    pub fn search(
        &self,
        stage: usize,
        seed: u64,
        arm: Arm,
        maps: &Maps,
        rows: &[Lesson],
    ) -> (Option<Rc<Program>>, Acquisition) {
        let all = catalogue(stage, seed);
        let n = all.len();
        let cap = if arm == Arm::Exhaustive {
            n
        } else {
            n.min(CAP)
        };
        let ordered = self.order(all, arm, seed, cap);
        evaluate(
            ordered,
            cap,
            arm,
            maps,
            rows,
            Cost {
                catalogue: n,
                ..Cost::default()
            },
            |r, _| self.build(r, stage),
        )
    }
}
