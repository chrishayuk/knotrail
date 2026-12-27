//! The steps of a history, and a generator that makes them from a seed.
use crate::{
    dice::Dice,
    model::{Kind, Model, Node, Use, MODULUS},
    plain::Evidence,
};
use knotrail::snapshot::Id;
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt,
};

/// One change to a session.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Change {
    /// A new tick with these observations.
    Observe(BTreeMap<Id, u64>),
    /// Put a value in the place of a result, or take it away again.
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
    /// Follow the commit of this graph.
    Revise(Model),
    /// A graph whose undelayed uses form a cycle. Every session must refuse it.
    Cycle(Model),
}
impl fmt::Display for Change {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Observe(values) => write!(f, "observe {values:?}"),
            Self::Intervene { tick, node, value } => {
                write!(
                    f,
                    "intervene at tick {tick} occurrence {node} with {value:?}"
                )
            }
            Self::Withdraw { tick, node } => write!(f, "withdraw tick {tick} occurrence {node}"),
            Self::Reinstate { tick, node } => write!(f, "reinstate tick {tick} occurrence {node}"),
            Self::Revise(model) => write!(f, "revise to{model}"),
            Self::Cycle(model) => write!(f, "try the cycle{model}"),
        }
    }
}
/// A field of a budget.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bound {
    Operations,
    Reads,
    Cost,
    Bytes,
}
/// What is done to the change in the sessions that are attacked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Attack {
    Nothing,
    /// First under a bound on logical work.
    Logical(Bound, u64),
    /// First under a bound on physical work.
    Physical(Bound, u64),
    /// First stopped after the engine asked so many times.
    Stop(u64),
    /// On demand: the change, then one place, then the rest. The numbers choose
    /// the place.
    Lazy(Option<(u64, u64)>),
    /// The change, then give up the results before some tick and compute
    /// them again. The number chooses the tick.
    Release(u64),
}
/// One step: a change that every contender makes, and what else happens to
/// some of them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Step {
    pub change: Change,
    pub attack: Attack,
    /// Changes tried in a probe before the change and taken back.
    pub probes: Vec<Change>,
    /// Save and resume afterwards, into an archive of so many bytes.
    pub restart: Option<u64>,
    /// Ask again to skip provenance afterwards.
    pub again: bool,
    /// Publish a row that differs in one use as an edit of that use.
    pub fine: bool,
    /// What happens to the sessions that compute on demand.
    pub unasked: Unasked,
}
/// Which tick a single result is asked for at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Asked {
    /// The last tick, which is the one just added after an observation.
    Last,
    /// Some tick, chosen by the number.
    Earlier(u64),
}
/// Before which tick results are given up.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cut {
    /// Before the number of ticks, so all of them.
    All,
    /// Before the last tick.
    OneLess,
    /// Before the first tick, so none.
    Zero,
}
/// What a step does to a session that computes on demand, around its change.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unasked {
    /// Compute with each change from now on, or on demand, without settling.
    pub eager: Option<bool>,
    /// A probe that adds so many ticks and asks for results in them. The
    /// second number chooses what.
    pub probe: Option<(u64, u64)>,
    /// How an observation is refused or stopped before it is made for good.
    pub refusal: Attack,
    /// Single results asked for after the change, each at an occurrence that
    /// the number chooses.
    pub demands: Vec<(Asked, u64)>,
    pub release: Option<Cut>,
    /// Save and resume afterwards, and compute nothing.
    pub restart: bool,
    /// Ask to skip provenance: after a settle, or as things stand.
    pub skip: Option<bool>,
    pub settle: bool,
}
impl Default for Unasked {
    fn default() -> Self {
        Self {
            eager: None,
            probe: None,
            refusal: Attack::Nothing,
            demands: vec![],
            release: None,
            restart: false,
            skip: None,
            settle: false,
        }
    }
}
impl fmt::Display for Step {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.change)?;
        write!(f, "\n    attack {:?}", self.attack)?;
        write!(f, ", restart {:?}", self.restart)?;
        write!(f, ", again {}, fine {}", self.again, self.fine)?;
        write!(f, "\n    on demand {:?}", self.unasked)?;
        for probe in &self.probes {
            write!(f, "\n    probe: {probe}")?;
        }
        Ok(())
    }
}
impl Evidence {
    /// Whether a change makes sense here. A history that lost a step can hold
    /// changes that no longer do.
    pub fn allows(&self, model: &Model, change: &Change) -> bool {
        let is_at = |tick: u64, node: &Id| tick < self.ticks() && model.nodes.contains_key(node);
        match change {
            Change::Observe(values) => values.keys().all(|n| model.nodes.contains_key(n)),
            Change::Intervene { tick, node, value } => {
                let is_replaced = self.replaced.contains_key(&(*tick, *node));
                is_at(*tick, node) && (value.is_some() || is_replaced)
            }
            Change::Withdraw { tick, node } => self.counted((*tick, *node)).is_some(),
            Change::Reinstate { tick, node } => self.withdrawn.contains(&(*tick, *node)),
            Change::Revise(next) => {
                let stay = model.nodes.keys().all(|n| next.nodes.contains_key(n));
                stay && next != model
            }
            // A replaced occurrence reads nothing, which cuts a cycle through
            // it, and the engine then accepts the commit. So only a cycle that
            // some tick has to compute is expected to be refused.
            Change::Cycle(next) => {
                let stay = model.nodes.keys().all(|n| next.nodes.contains_key(n));
                let closes = |(id, node): &(&Id, &Node)| model.nodes.get(id) != Some(node);
                let on_it: Vec<Id> = next
                    .nodes
                    .iter()
                    .filter(closes)
                    .map(|(id, _)| *id)
                    .collect();
                let is_whole = |tick| {
                    !on_it
                        .iter()
                        .any(|n| self.replaced.contains_key(&(tick, *n)))
                };
                stay && !on_it.is_empty() && (0..self.ticks()).any(is_whole)
            }
        }
    }
    /// Make a change that a session accepted.
    pub fn apply(&mut self, model: &mut Model, change: &Change) {
        match change {
            Change::Observe(values) => self.observed.push(values.clone()),
            Change::Intervene { tick, node, value } => {
                match value {
                    Some(value) => self.replaced.insert((*tick, *node), *value),
                    None => self.replaced.remove(&(*tick, *node)),
                };
            }
            Change::Withdraw { tick, node } => {
                self.withdrawn.insert((*tick, *node));
            }
            Change::Reinstate { tick, node } => {
                self.withdrawn.remove(&(*tick, *node));
            }
            Change::Revise(next) => *model = next.clone(),
            Change::Cycle(_) => {}
        }
    }
}

const RANK_GAP: u64 = 16;
const MOST_NODES: usize = 12;
const MOST_USES: usize = 5;
const MOST_DELAY: u64 = 3;
const MOST_WEIGHT: u64 = 4;
const MOST_NEEDED: u64 = 3;
const MOST_BOUND: u64 = 7;
const MOST_ASKED: u64 = 12;
const VALUE_BYTES: u64 = 8;
/// Sizes of the archive that a restart goes through: no room for results, room
/// for a few, room for all.
const CAPACITIES: [u64; 3] = [0, 48, 1 << 20];
const BOUNDS: [Bound; 4] = [Bound::Operations, Bound::Reads, Bound::Cost, Bound::Bytes];

/// Makes a history, keeping track of what each step leaves behind.
#[derive(Clone)]
pub struct Maker {
    dice: Dice,
    model: Model,
    evidence: Evidence,
    /// An undelayed use only reads a lower rank, so there is no cycle. Ranks
    /// are scattered, so the order of IDs says nothing about who reads whom.
    ranks: BTreeMap<Id, u64>,
    last_edge: Id,
    past: Vec<Model>,
}
impl Maker {
    pub fn new(seed: u64) -> Self {
        let mut maker = Self {
            dice: Dice::new(seed),
            model: Model::default(),
            evidence: Evidence::default(),
            ranks: BTreeMap::new(),
            last_edge: 0,
            past: vec![],
        };
        let count = 4 + maker.dice.below(5);
        let mut ranks: Vec<u64> = (1..=count).map(|rank| rank * RANK_GAP).collect();
        for id in 1..=count {
            let at = maker.dice.below(ranks.len() as u64) as usize;
            maker.ranks.insert(id, ranks.swap_remove(at));
            let node = maker.node();
            maker.model.nodes.insert(id, node);
        }
        for id in 1..=count {
            for _ in 0..maker.dice.below(4) {
                let edge = maker.edge(id);
                if let Some(node) = maker.model.nodes.get_mut(&id) {
                    node.uses.push(edge);
                }
            }
        }
        maker.past.push(maker.model.clone());
        maker
    }
    pub fn model(&self) -> &Model {
        &self.model
    }
    fn node(&mut self) -> Node {
        Node {
            kind: self.kind(),
            needed: self.dice.below(MOST_NEEDED),
            uses: vec![],
        }
    }
    /// Plain arithmetic is more common than waiting.
    fn kind(&mut self) -> Kind {
        let common = [Kind::Sum, Kind::Sum, Kind::Max, Kind::First, Kind::Audit];
        let any = [&common[..], &Kind::ALL[..]].concat();
        self.dice.pick(&any).unwrap_or(Kind::Sum)
    }
    fn some_node(&mut self) -> Id {
        let ids: Vec<Id> = self.model.nodes.keys().copied().collect();
        self.dice.pick(&ids).unwrap_or(1)
    }
    fn below(&self, owner: Id) -> Vec<Id> {
        let rank = self.ranks[&owner];
        let lower = self.ranks.iter().filter(|(_, other)| **other < rank);
        lower.map(|(id, _)| *id).collect()
    }
    /// A new use for an occurrence: of now if that closes no cycle, or of an
    /// earlier tick, where it can read anything and itself.
    fn edge(&mut self, owner: Id) -> Use {
        self.last_edge += 1;
        let lower = self.below(owner);
        let is_delayed = lower.is_empty() || self.dice.chance(3);
        let (target, delay) = match is_delayed {
            true => (self.some_node(), 1 + self.dice.below(MOST_DELAY)),
            false => (self.dice.pick(&lower).unwrap_or(owner), 0),
        };
        Use {
            id: self.last_edge,
            target,
            weight: self.dice.below(MOST_WEIGHT),
            delay,
            alone: self.dice.chance(2),
            maybe: self.dice.chance(4),
        }
    }
    /// The next step, made on the maker's own copy of the graph and evidence.
    pub fn step(&mut self) -> Step {
        let mut probes = vec![];
        if self.dice.chance(3) {
            let mut trial = self.clone();
            for _ in 0..1 + self.dice.below(3) {
                probes.push(trial.change());
            }
            // Names used in a trial are not given again.
            self.last_edge = trial.last_edge;
            self.dice = trial.dice;
        }
        Step {
            probes,
            change: self.change(),
            attack: self.attack(),
            restart: self
                .dice
                .chance(5)
                .then(|| self.dice.pick(&CAPACITIES).unwrap_or(0)),
            again: self.dice.chance(8),
            fine: self.dice.chance(2),
            unasked: self.unasked(),
        }
    }
    fn unasked(&mut self) -> Unasked {
        let mut demands = vec![];
        for _ in 0..self.dice.below(3).saturating_sub(self.dice.below(2)) {
            let asked = match self.dice.chance(2) {
                true => Asked::Last,
                false => Asked::Earlier(self.dice.roll()),
            };
            demands.push((asked, self.dice.roll()));
        }
        let cuts = [Cut::All, Cut::OneLess, Cut::Zero];
        Unasked {
            eager: self.dice.chance(6).then(|| self.dice.chance(3)),
            probe: self
                .dice
                .chance(5)
                .then(|| (1 + self.dice.below(3), self.dice.roll())),
            refusal: match self.attack() {
                Attack::Lazy(_) | Attack::Release(_) => Attack::Nothing,
                attack => attack,
            },
            demands,
            release: self.dice.pick(&cuts).filter(|_| self.dice.chance(8)),
            restart: self.dice.chance(10),
            skip: self.dice.chance(6).then(|| self.dice.chance(2)),
            settle: self.dice.chance(12),
        }
    }
    fn attack(&mut self) -> Attack {
        let bound = self.dice.pick(&BOUNDS).unwrap_or(Bound::Operations);
        let most = match bound {
            Bound::Bytes => self.dice.below(MOST_BOUND) * VALUE_BYTES,
            _ => self.dice.below(MOST_BOUND),
        };
        match self.dice.below(10) {
            0 | 1 => Attack::Logical(bound, most),
            2 | 3 => Attack::Physical(bound, most),
            4 | 5 => Attack::Stop(self.dice.below(MOST_ASKED)),
            6 => Attack::Lazy(None),
            7 => Attack::Lazy(Some((self.dice.roll(), self.dice.roll()))),
            8 => Attack::Release(self.dice.roll()),
            _ => Attack::Nothing,
        }
    }
    fn change(&mut self) -> Change {
        let roll = self.dice.below(100);
        let change = match (self.evidence.ticks(), roll) {
            (0, 0..=74) | (_, 0..=34) => self.observation(),
            (0, _) | (_, 35..=61) => Change::Revise(self.revision()),
            (_, 62..=65) => Change::Cycle(self.cycle()),
            (_, 66..=81) => self.correction(),
            _ => self.withdrawal(),
        };
        self.evidence.apply(&mut self.model, &change);
        if let Change::Revise(model) = &change {
            self.past.push(model.clone());
        }
        change
    }
    fn observation(&mut self) -> Change {
        let mut values = BTreeMap::new();
        for _ in 0..self.dice.below(4) {
            values.insert(self.some_node(), self.dice.below(MODULUS));
        }
        Change::Observe(values)
    }
    fn correction(&mut self) -> Change {
        let replaced: Vec<_> = self.evidence.replaced.keys().copied().collect();
        match self.dice.pick(&replaced).filter(|_| self.dice.chance(2)) {
            Some((tick, node)) => Change::Intervene {
                tick,
                node,
                value: None,
            },
            None => Change::Intervene {
                tick: self.dice.below(self.evidence.ticks()),
                node: self.some_node(),
                value: Some(self.dice.below(MODULUS)),
            },
        }
    }
    fn withdrawal(&mut self) -> Change {
        let withdrawn: Vec<_> = self.evidence.withdrawn.iter().copied().collect();
        let mut counted = vec![];
        for (tick, values) in self.evidence.observed.iter().enumerate() {
            let places = values.keys().map(|node| (tick as u64, *node));
            counted.extend(places.filter(|place| !self.evidence.withdrawn.contains(place)));
        }
        let back = self.dice.pick(&withdrawn).filter(|_| self.dice.chance(2));
        match (back, self.dice.pick(&counted)) {
            (Some((tick, node)), _) => Change::Reinstate { tick, node },
            (None, Some((tick, node))) => Change::Withdraw { tick, node },
            (None, None) => self.observation(),
        }
    }
    /// The graph with an undelayed use that closes a cycle of one or two.
    fn cycle(&mut self) -> Model {
        let mut model = self.model.clone();
        let (from, to) = (self.some_node(), self.some_node());
        for (owner, target) in BTreeSet::from([(from, to), (to, from)]) {
            self.last_edge += 1;
            let edge = Use {
                id: self.last_edge,
                target,
                weight: 1,
                delay: 0,
                alone: self.dice.chance(2),
                maybe: false,
            };
            if let Some(node) = model.nodes.get_mut(&owner) {
                node.uses.push(edge);
            }
        }
        model
    }
    /// Another graph: an earlier one, or this one with one or two edits.
    fn revision(&mut self) -> Model {
        let nodes = |model: &Model| model.nodes.keys().copied().collect::<Vec<Id>>();
        let now = nodes(&self.model);
        let earlier = self
            .past
            .iter()
            .filter(|old| nodes(old) == now && **old != self.model);
        let earlier: Vec<&Model> = earlier.collect();
        if let Some(old) = self.dice.pick(&earlier).filter(|_| self.dice.chance(6)) {
            return old.clone();
        }
        let mut model = self.model.clone();
        let edits = 1 + self.dice.below(2);
        let mut tries = 0;
        while (model == self.model || tries < edits) && tries < 64 {
            self.mutate(&mut model);
            tries += 1;
        }
        model
    }
    fn mutate(&mut self, model: &mut Model) {
        let owner = self.some_node();
        let kind = self.dice.below(12);
        let ticks = self.evidence.ticks();
        let lower = self.below(owner);
        let count = model.nodes.len();
        let Some(node) = model.nodes.get_mut(&owner) else {
            return;
        };
        match kind {
            0..=2 if node.uses.len() < MOST_USES => {
                let mut edge = self.edge(owner);
                let slot = self.dice.below(node.uses.len() as u64 + 1) as usize;
                match (kind, self.dice.pick(&node.uses)) {
                    // The same target twice in one row.
                    (1, Some(twin)) => (edge.target, edge.delay) = (twin.target, twin.delay),
                    // A use that reads nothing yet and counts at a later tick.
                    (2, _) => (edge.delay, edge.weight) = (ticks + self.dice.below(2), 1),
                    _ => {}
                }
                if edge.delay == 0 && !lower.contains(&edge.target) {
                    edge.delay = 1;
                }
                node.uses.insert(slot, edge);
            }
            3 => node.kind = self.kind(),
            4 => node.needed = self.dice.below(MOST_NEEDED),
            5 if count < MOST_NODES => self.twin(model, owner),
            _ => self.rewire(kind, node, &lower),
        }
    }
    /// Change one use of a row, remove it or move it.
    fn rewire(&mut self, kind: u64, node: &mut Node, lower: &[Id]) {
        let count = node.uses.len() as u64;
        if count == 0 {
            return;
        }
        let slot = self.dice.below(count) as usize;
        let other = self.dice.below(count) as usize;
        let edge = node.uses[slot];
        match kind {
            6 => drop(node.uses.remove(slot)),
            7 => node.uses.swap(slot, other),
            8 => node.uses[slot].weight = self.dice.below(MOST_WEIGHT),
            9 => node.uses[slot].alone = !edge.alone,
            10 => node.uses[slot].maybe = !edge.maybe,
            _ if edge.delay == 0 || !lower.contains(&edge.target) => {
                node.uses[slot].delay = 1 + self.dice.below(MOST_DELAY);
            }
            _ => node.uses[slot].delay = 0,
        }
    }
    /// A second occurrence that declares what another one does, and so
    /// computes equal values until something tells them apart.
    fn twin(&mut self, model: &mut Model, original: Id) {
        let rank = self.ranks[&original] + 1;
        if self.ranks.values().any(|taken| *taken == rank) {
            return;
        }
        let id = model.nodes.keys().max().map_or(1, |last| last + 1);
        let mut node = model.nodes[&original].clone();
        for edge in &mut node.uses {
            self.last_edge += 1;
            edge.id = self.last_edge;
        }
        self.ranks.insert(id, rank);
        model.nodes.insert(id, node);
    }
}
/// The first graph and the steps that a seed stands for.
pub fn history(seed: u64, steps: u64) -> (Model, Vec<Step>) {
    let mut maker = Maker::new(seed);
    let first = maker.model().clone();
    (first, (0..steps).map(|_| maker.step()).collect())
}
