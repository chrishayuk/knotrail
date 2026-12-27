//! Random histories of a graph that learns: its first commits, what its
//! editors teach, and the changes made to it.
use crate::{
    dice::Dice,
    lessons::{Lesson, Lessons},
    model::{Kind, Model, Node, Use, MODULUS},
    plain::Evidence,
};
use knotrail::snapshot::Id;
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt,
};

/// Occurrences up to this one never read one that can be removed, and those
/// are all that a removable one reads without delay. So nothing learned can
/// close a cycle.
const GROUND: Id = 2;
/// Occurrences that lessons add and remove start here.
const FIRST_EXTRA: Id = 50;
/// Uses of an owner are numbered from its ID times this.
const USES_EACH: Id = 100;
const MOST_PERMANENT: u64 = 5;
const MOST_EXTRAS: u64 = 3;
const MOST_POOL: u64 = 4;
const MOST_ROW: u64 = 3;
const MOST_DELAY: u64 = 2;
const MOST_WEIGHT: u64 = 3;
const MOST_NEEDED: u64 = 2;
const MOST_EDITORS: u64 = 3;
const MOST_BASES: u64 = 3;
const MOST_BOUND: u64 = 6;
const MOST_ASKS: u64 = 3;
const MOST_TRIALS: u64 = 3;

/// One change to an evolution.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Act {
    Observe(BTreeMap<Id, u64>),
    Intervene {
        tick: u64,
        node: Id,
        value: Option<u64>,
    },
    Withdraw {
        tick: u64,
        node: Id,
    },
    Reinstate {
        tick: u64,
        node: Id,
    },
    /// Start from another first commit, by its number.
    Rebase(usize),
}
impl fmt::Display for Act {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Observe(values) => write!(f, "observe {values:?} at a new tick"),
            Self::Intervene { tick, node, value } => {
                write!(f, "intervene at tick {tick}, occurrence {node}: {value:?}")
            }
            Self::Withdraw { tick, node } => write!(f, "withdraw tick {tick}, occurrence {node}"),
            Self::Reinstate { tick, node } => {
                write!(f, "reinstate tick {tick}, occurrence {node}")
            }
            Self::Rebase(to) => write!(f, "rebase onto first commit {to}"),
        }
    }
}
/// What is tried on one contender before the change is made for good.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Attack {
    Nothing,
    /// Allow only so many operations, logically.
    Operations(u64),
    /// Allow only so many physical reads.
    Reads(u64),
    /// Stop the call when it asks for the so-manieth time.
    Stop(u64),
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Step {
    pub act: Act,
    /// Changes made in a probe first, and taken back.
    pub trials: Vec<Act>,
    pub attack: Attack,
    /// Whether the contenders that save do so and resume after this step.
    pub restart: bool,
    /// Places asked for on demand, as numbers to take a tick and an
    /// occurrence from.
    pub asks: Vec<(u64, u64)>,
}
impl fmt::Display for Step {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Self {
            act,
            trials,
            attack,
            restart,
            asks,
        } = self;
        write!(
            f,
            "{act} (probes {}, attack {attack:?}, restart {restart}, asks {asks:?})",
            trials.len()
        )
    }
}
pub struct Script {
    /// First commits. The evolution starts on the first of them.
    pub bases: Vec<Model>,
    pub lessons: Lessons,
    pub steps: Vec<Step>,
    /// Whether any value can depend on how an input came about, which the
    /// plain evaluator has to be told by a cold run.
    pub has_audit: bool,
}
struct Maker {
    dice: Dice,
    kinds: Vec<Kind>,
    permanent: Vec<Id>,
    extras: Vec<Id>,
    /// The uses that an owner can have. Rows are drawn from them, so a use
    /// that a lesson removes can come back under the same ID.
    pools: BTreeMap<Id, Vec<Use>>,
    /// For each occurrence that can be removed, the use each reader has of it.
    readers: BTreeMap<Id, Vec<(Id, Use)>>,
    shadow: Evidence,
}
impl Maker {
    fn new(seed: u64, has_audit: bool) -> Self {
        let mut dice = Dice::new(seed);
        let kinds = Kind::ALL.into_iter();
        let kinds = kinds.filter(|kind| has_audit || *kind != Kind::Audit);
        let count = GROUND + 1 + dice.below(MOST_PERMANENT - GROUND);
        let extras = 1 + dice.below(MOST_EXTRAS);
        let mut maker = Self {
            dice,
            kinds: kinds.collect(),
            permanent: (1..=count).collect(),
            extras: (FIRST_EXTRA..FIRST_EXTRA + extras).collect(),
            pools: BTreeMap::new(),
            readers: BTreeMap::new(),
            shadow: Evidence::default(),
        };
        maker.pool();
        maker
    }
    fn edge(&mut self, id: Id, target: Id, delay: u64) -> Use {
        Use {
            id,
            target,
            weight: 1 + self.dice.below(MOST_WEIGHT),
            delay,
            alone: self.dice.chance(2),
            maybe: self.dice.chance(3),
        }
    }
    fn pool(&mut self) {
        let owners: Vec<Id> = self.permanent.iter().chain(&self.extras).copied().collect();
        for owner in owners {
            let is_extra = owner >= FIRST_EXTRA;
            let mut pool = vec![];
            for at in 0..1 + self.dice.below(MOST_POOL) {
                let delay = match self.dice.chance(3) {
                    true => 1 + self.dice.below(MOST_DELAY),
                    false => 0,
                };
                let below = if is_extra { GROUND + 1 } else { owner };
                let reach = match delay {
                    0 => self
                        .permanent
                        .iter()
                        .filter(|id| **id < below)
                        .copied()
                        .collect(),
                    _ => self.permanent.clone(),
                };
                if let Some(target) = self.dice.pick(&reach) {
                    pool.push(self.edge(owner * USES_EACH + at, target, delay));
                }
            }
            self.pools.insert(owner, pool);
        }
        let above: Vec<Id> = self
            .permanent
            .iter()
            .filter(|id| **id > GROUND)
            .copied()
            .collect();
        for (at, extra) in self.extras.clone().into_iter().enumerate() {
            let mut readers = BTreeSet::from([self.dice.pick(&above).unwrap_or(GROUND + 1)]);
            readers.extend(self.dice.pick(&above).filter(|_| self.dice.chance(3)));
            let uses = readers.into_iter().map(|reader| {
                let id = reader * USES_EACH + USES_EACH / 2 + at as u64;
                (reader, self.edge(id, extra, 0))
            });
            let uses = uses.collect();
            self.readers.insert(extra, uses);
        }
    }
    /// Some uses of an owner's pool, in any order.
    fn row(&mut self, owner: Id) -> Vec<Use> {
        let mut pool = self.pools.get(&owner).cloned().unwrap_or_default();
        let mut row = vec![];
        for _ in 0..self.dice.below(MOST_ROW + 1) {
            if !pool.is_empty() {
                let at = self.dice.below(pool.len() as u64) as usize;
                row.push(pool.remove(at));
            }
        }
        row
    }
    fn node(&mut self, owner: Id) -> Node {
        Node {
            kind: self.dice.pick(&self.kinds).unwrap_or(Kind::Sum),
            needed: self.dice.below(MOST_NEEDED + 1),
            uses: self.row(owner),
        }
    }
    fn base(&mut self) -> Model {
        let mut model = Model::default();
        for owner in self.permanent.clone() {
            let node = self.node(owner);
            model.nodes.insert(owner, node);
        }
        model
    }
    /// A row of a reader with its use of an occurrence that can be removed.
    fn reading(&mut self, reader: Id, edge: Use) -> Lesson {
        let mut row = self.row(reader);
        let at = self.dice.below(row.len() as u64 + 1) as usize;
        row.insert(at, edge);
        Lesson::Row(reader, row)
    }
    fn put(&mut self, extra: Id) -> Lesson {
        let kind = self.dice.pick(&self.kinds).unwrap_or(Kind::Sum);
        Lesson::Put(extra, kind, self.dice.below(MOST_NEEDED + 1))
    }
    /// What one value of an editor teaches.
    fn batch(&mut self) -> Vec<Lesson> {
        let extra = self.dice.pick(&self.extras).unwrap_or(FIRST_EXTRA);
        let readers = self.readers.get(&extra).cloned().unwrap_or_default();
        let owner = self.dice.pick(&self.permanent).unwrap_or(GROUND);
        match self.dice.below(20) {
            0..=4 => vec![],
            5..=8 => vec![Lesson::Row(owner, self.row(owner))],
            // Add an occurrence, or declare it again, with some who read it.
            9..=13 => {
                let mut batch = vec![self.put(extra), Lesson::Row(extra, self.row(extra))];
                for (reader, edge) in readers {
                    if self.dice.chance(2) || batch.len() == 2 {
                        batch.push(self.reading(reader, edge));
                    }
                }
                batch
            }
            // Remove it, whether it is there or not.
            14..=17 => {
                let mut batch = vec![self.put(extra), Lesson::Row(extra, vec![])];
                for (reader, _) in readers {
                    batch.push(Lesson::Row(reader, self.row(reader)));
                }
                batch.push(Lesson::Remove(extra));
                batch
            }
            // Lessons that apply only to some graphs.
            18 => vec![Lesson::Remove(extra)],
            _ => match readers.first() {
                Some((reader, edge)) => vec![self.reading(*reader, *edge)],
                None => vec![],
            },
        }
    }
    fn lessons(&mut self) -> Lessons {
        let mut lessons = Lessons::new();
        let all: Vec<Id> = self.permanent.iter().chain(&self.extras).copied().collect();
        for _ in 0..1 + self.dice.below(MOST_EDITORS) {
            let editor = self.dice.pick(&all).unwrap_or(GROUND);
            lessons.insert(editor, (0..MODULUS).map(|_| self.batch()).collect());
        }
        lessons
    }
    fn place(&mut self, editors: &[Id]) -> (u64, Id) {
        let all: Vec<Id> = self.permanent.iter().chain(&self.extras).copied().collect();
        let from = match self.dice.below(6) {
            0..=2 => editors,
            3..=4 => &self.permanent,
            _ => &all,
        };
        let node = self.dice.pick(from).unwrap_or(GROUND);
        (self.dice.below(self.shadow.ticks()), node)
    }
    fn act(&mut self, editors: &[Id], bases: usize) -> Act {
        let (tick, node) = self.place(editors);
        let some = |keys: Vec<(u64, Id)>, dice: &mut Dice| dice.pick(&keys);
        match self.dice.below(20) {
            0..=8 => {
                let mut values = BTreeMap::new();
                for _ in 0..self.dice.below(4) {
                    let (_, node) = self.place(editors);
                    if node < FIRST_EXTRA || self.dice.chance(3) {
                        values.insert(node, self.dice.below(MODULUS));
                    }
                }
                Act::Observe(values)
            }
            9..=13 => {
                let replaced = self.shadow.replaced.keys().copied().collect();
                match some(replaced, &mut self.dice).filter(|_| self.dice.chance(3)) {
                    Some((tick, node)) => Act::Intervene {
                        tick,
                        node,
                        value: None,
                    },
                    None => Act::Intervene {
                        tick,
                        node,
                        value: Some(self.dice.below(MODULUS)),
                    },
                }
            }
            14..=15 => {
                let seen = self.shadow.observed.iter().enumerate();
                let seen = seen.flat_map(|(tick, all)| all.keys().map(move |n| (tick as u64, *n)));
                match some(seen.collect(), &mut self.dice) {
                    Some((tick, node)) => Act::Withdraw { tick, node },
                    None => Act::Observe(BTreeMap::new()),
                }
            }
            16..=17 => {
                let gone = self.shadow.withdrawn.iter().copied().collect();
                match some(gone, &mut self.dice) {
                    Some((tick, node)) => Act::Reinstate { tick, node },
                    None => Act::Withdraw { tick, node },
                }
            }
            _ => Act::Rebase(self.dice.below(bases as u64) as usize),
        }
    }
    /// Follow a change as if it were accepted, to aim later ones.
    fn follow(&mut self, act: &Act) {
        match act {
            Act::Observe(values) => self.shadow.observed.push(values.clone()),
            Act::Intervene { tick, node, value } => {
                match value {
                    Some(value) => self.shadow.replaced.insert((*tick, *node), *value),
                    None => self.shadow.replaced.remove(&(*tick, *node)),
                };
            }
            Act::Withdraw { tick, node } => {
                self.shadow.withdrawn.insert((*tick, *node));
            }
            Act::Reinstate { tick, node } => {
                self.shadow.withdrawn.remove(&(*tick, *node));
            }
            Act::Rebase(_) => {}
        }
    }
    fn step(&mut self, editors: &[Id], bases: usize) -> Step {
        let act = self.act(editors, bases);
        let trials = match self.dice.chance(3) {
            true => (0..1 + self.dice.below(MOST_TRIALS))
                .map(|_| self.act(editors, bases))
                .collect(),
            false => vec![],
        };
        let attack = match self.dice.below(8) {
            0 => Attack::Operations(self.dice.below(MOST_BOUND)),
            1 => Attack::Reads(self.dice.below(MOST_BOUND * MOST_BOUND)),
            2 => Attack::Stop(self.dice.below(MOST_BOUND * MOST_BOUND)),
            _ => Attack::Nothing,
        };
        let asks = (0..self.dice.below(MOST_ASKS + 1))
            .map(|_| (self.dice.roll(), self.dice.roll()))
            .collect();
        self.follow(&act);
        Step {
            act,
            trials,
            attack,
            restart: self.dice.chance(4),
            asks,
        }
    }
}
/// The history that a seed names.
pub fn script(seed: u64, steps: u64) -> Script {
    let has_audit = seed % 2 == 1;
    let mut maker = Maker::new(seed, has_audit);
    let bases: Vec<Model> = (0..1 + maker.dice.below(MOST_BASES))
        .map(|_| maker.base())
        .collect();
    let lessons = maker.lessons();
    let editors: Vec<Id> = lessons.keys().copied().collect();
    let steps = (0..steps).map(|_| maker.step(&editors, bases.len()));
    Script {
        steps: steps.collect(),
        bases,
        lessons,
        has_audit,
    }
}
/// Every occurrence that a history can name.
pub fn all_ids(script: &Script) -> BTreeSet<Id> {
    let mut ids: BTreeSet<Id> = script
        .bases
        .iter()
        .flat_map(|m| m.nodes.keys())
        .copied()
        .collect();
    for lesson in script.lessons.values().flatten().flatten() {
        if let Lesson::Put(id, ..) = lesson {
            ids.insert(*id);
        }
    }
    ids.extend(script.lessons.keys());
    ids
}
