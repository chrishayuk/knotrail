//! One computation never stops. Another is told the same, and between its calls it
//! is saved, loses results and goes on from what is left. **A missing result may
//! cost work. It never changes an answer.**
//!
//! What is lost, and how the other one goes on, is a [`GoesOn`]. What both are told
//! besides the usual calls is a list of [`Extra`]. So another way to go on, or
//! another kind of call, needs no other test.
use crate::{
    learning::{base, body, wire, LEARNED, LIMITS},
    logged::{seen, seen_ids, Pupil, Seen, PROMPT, WAITS},
    random::Random,
};
use knotrail::{compute::*, ordered2::*, Pin};

pub const NODES: u64 = 14;
/// Ticks after which nothing is lost any more. What is predicted then has to be
/// right too.
const AFTER: usize = 3;

/// A session, or an evolution, which learns.
pub enum Runs {
    Session(Box<Session<Pupil>>),
    Evolution(Box<Evolution<Pupil>>),
}
pub type Told = Result<Vec<Pin>, String>;
fn told<T, E: std::fmt::Debug>(done: Result<T, E>, learned: impl FnOnce(T) -> Vec<Pin>) -> Told {
    done.map(learned).map_err(|e| format!("{e:?}"))
}
fn learned(evolved: Evolved) -> Vec<Pin> {
    evolved.commits.iter().map(Commit::pin).collect()
}
impl Runs {
    pub fn session(&self) -> &Session<Pupil> {
        match self {
            Self::Session(s) => s,
            Self::Evolution(e) => e.session(),
        }
    }
    pub fn settle(&mut self, store: &Store<'_>) {
        match self {
            Self::Session(s) => _ = s.settle(&tip(store, s)).unwrap(),
            Self::Evolution(e) => _ = e.settle(store).unwrap(),
        }
    }
    pub fn intervene(
        &mut self,
        store: &mut Store<'_>,
        (tick, node): (u64, u64),
        value: Option<f64>,
    ) -> Told {
        match self {
            Self::Session(s) => {
                let done = s.intervene(&tip(store, s), tick, node, value);
                told(done, |_| vec![])
            }
            Self::Evolution(e) => told(e.intervene(store, tick, node, value), learned),
        }
    }
    /// Ask for everything that is lost, one after another from the last tick on. An
    /// occurrence that the graph of a tick never had is refused, and stays lost.
    fn bring_back(&mut self, store: &Store<'_>) {
        for tick in (0..self.session().ticks()).rev() {
            for id in seen_ids() {
                if self.session().status(tick, id) == Some(Status::Lost) {
                    _ = self.demand(store, tick, id);
                }
            }
        }
    }
    fn demand(&mut self, store: &Store<'_>, tick: u64, node: u64) -> Told {
        match self {
            Self::Session(s) => told(s.demand(&tip(store, s), tick, [node]), |_| vec![]),
            Self::Evolution(e) => told(e.demand(store, tick, [node]), |_| vec![]),
        }
    }
    pub fn observe(&mut self, store: &mut Store<'_>, values: Vec<(u64, f64)>) -> Told {
        match self {
            Self::Session(s) => told(s.observe(&tip(store, s), values), |_| vec![]),
            Self::Evolution(e) => told(e.observe(store, values), learned),
        }
    }
}
fn tip<'s>(store: &'s Store<'s>, session: &Session<Pupil>) -> Graph<'s> {
    Graph::open(store, session.revision()).unwrap()
}
/// What goes on after a call, and the store that it goes on with.
pub type Next = (Runs, Store<'static>);
pub trait GoesOn {
    /// Every commit of the graphs to begin with.
    fn begin(&mut self, commits: &[Commit]) -> Store<'static>;
    /// Go on after a call. None if there was no interruption.
    fn go_on(&mut self, runs: &mut Runs, store: &mut Store<'static>) -> Option<Next>;
    /// Whether settling leaves something lost, as it does before a checkpoint.
    fn leaves_lost(&self) -> bool {
        false
    }
}
/// A call besides those that every history has.
pub type Extra = fn(&mut Runs, &mut Store<'_>, &Call) -> Told;

/// One call, so that both can be told the same.
#[derive(Clone, Debug)]
pub struct Call {
    choice: u64,
    pub tick: u64,
    pub node: u64,
    pub value: f64,
    waits: Option<f64>,
    pub base: Pin,
}
/// Calls that every history has, by how often they come.
const USUAL: u64 = 22;
impl Call {
    fn any(r: &mut Random, ticks: u64, bases: &[Pin], extra: &[Extra]) -> Self {
        Self {
            choice: r.next(USUAL + 2 * extra.len() as u64),
            tick: r.next(ticks + 1),
            node: match r.next(5) {
                0 => LEARNED + r.next(NODES),
                _ => 1 + r.next(NODES),
            },
            value: r.number(),
            waits: (r.next(3) > 0).then(|| r.number()),
            base: bases[r.next(bases.len() as u64) as usize],
        }
    }
    /// A replacement, a withdrawal or one of them taken back.
    fn changes_the_past(&self) -> bool {
        (12..=17).contains(&self.choice)
    }
    fn observed(&self) -> Vec<(u64, f64)> {
        // Often nothing is observed. Then only what reads an earlier tick changes.
        let mut values = vec![];
        if self.choice < 6 {
            values.push((PROMPT, self.value));
            values.extend(self.waits.map(|value| (WAITS, value)));
        }
        values
    }
    fn to(&self, runs: &mut Runs, store: &mut Store<'_>, extra: &[Extra]) -> Told {
        let Self {
            tick, node, value, ..
        } = *self;
        let source = PROMPT + node % 2;
        let nothing = |_| vec![];
        match (self.choice, runs) {
            (0..=11, runs) => runs.observe(store, self.observed()),
            (choice @ 12..=15, runs) => {
                runs.intervene(store, (tick, node), (choice < 15).then_some(value))
            }
            (16, Runs::Evolution(e)) => told(e.withdraw(store, tick, source), learned),
            (16, Runs::Session(s)) => told(s.withdraw(&tip(store, s), tick, source), nothing),
            (17, Runs::Evolution(e)) => told(e.reinstate(store, tick, source), learned),
            (17, Runs::Session(s)) => told(s.reinstate(&tip(store, s), tick, source), nothing),
            (18, Runs::Evolution(e)) => told(e.rebase(store, self.base), learned),
            (18, Runs::Session(s)) => {
                let graph = Graph::open(store, self.base).unwrap();
                told(s.revise_from(&graph, tick, None), nothing)
            }
            (19, Runs::Evolution(e)) => e.probe(|probe| {
                _ = probe.intervene(store, tick, node, Some(value));
                told(probe.observe(store, []), learned)
            }),
            (19, Runs::Session(s)) => {
                let graph = tip(store, s);
                s.probe(|probe| {
                    _ = probe.intervene(&graph, tick, node, Some(value));
                    told(probe.observe(&graph, []), nothing)
                })
            }
            (20, Runs::Evolution(e)) => {
                e.release(store, tick).unwrap();
                Ok(vec![])
            }
            (20, Runs::Session(s)) => {
                s.release(&tip(store, s), tick).unwrap();
                Ok(vec![])
            }
            (21, runs) => runs.demand(store, tick, node),
            (choice, runs) => extra[(choice - USUAL) as usize / 2](runs, store, self),
        }
    }
}
/// What the histories came across.
#[derive(Debug, Default)]
pub struct Met {
    pub calls: usize,
    pub refused: usize,
    pub learned: usize,
    /// How often it went on from what was left, and how often something that had
    /// held was in doubt then.
    pub interrupted: usize,
    pub lossy: usize,
    /// How often a result was lost. A checkpoint can also compute one that was in doubt.
    pub lost: usize,
    /// Changes of the past with more than half of all ticks after them, that were not
    /// refused.
    pub deep: usize,
    pub indexed: usize,
}
/// Two graphs with somebody who reads what changes by itself, once and twice
/// removed, at the same tick.
fn graphs(store: &mut Store<'_>) -> Vec<Commit> {
    let more = [
        Edit::PutNode(9, body("Sum", 0.5)),
        Edit::SetRow(9, vec![wire(90, 3, 1.0, 0)]),
        Edit::PutNode(10, body("Sum", 0.0)),
        Edit::SetRow(10, vec![wire(91, 9, 1.0, 0), wire(92, 1, 1.0, 0)]),
        Edit::PutNode(11, body("Sum", 0.0)),
        Edit::SetRow(11, vec![wire(93, 8, 0.5, 0)]),
        Edit::PutNode(12, body("Sum", 1.0)),
        Edit::SetRow(12, vec![wire(94, 11, 1.0, 0), wire(95, 10, 0.5, 1)]),
        // Further back than most of what is saved in between.
        Edit::PutNode(13, body("Sum", 0.0)),
        Edit::SetRow(13, vec![wire(96, 9, 1.0, 7)]),
        Edit::PutNode(14, body("Sum", 0.0)),
        Edit::SetRow(14, vec![wire(97, 13, 1.0, 0)]),
    ];
    let graph = |extra| {
        let edits: Vec<_> = base(extra).into_iter().chain(more.clone()).collect();
        let first = commit(store, &[], &edits).unwrap();
        first.clone().admit(store).unwrap();
        first
    };
    [0.0, 0.25].map(graph).into()
}
pub struct History<'a> {
    pub seed: u64,
    pub calls: usize,
    pub evolves: bool,
    pub evaluation: Evaluation,
    pub extra: &'a [Extra],
}
impl History<'_> {
    pub fn pupil(&self) -> Pupil {
        Pupil::new(match self.seed % 4 {
            0 => 0,
            1 => u64::MAX,
            _ => self.seed.wrapping_mul(0x9E37_79B9_7F4A_7C15),
        })
    }
    pub fn options(&self) -> Options {
        Options {
            evaluation: self.evaluation,
            ..LIMITS
        }
    }
    fn start(&self, store: &Store<'_>, base: Pin) -> Runs {
        let graph = Graph::open(store, base).unwrap();
        let (ops, options) = (self.pupil(), self.options());
        match self.evolves {
            true => Runs::Evolution(Box::new(Evolution::new(ops, &graph, options).unwrap())),
            false => Runs::Session(Box::new(Session::new(ops, &graph, options).unwrap())),
        }
    }
    /// One that nobody told anything yet.
    #[allow(dead_code)]
    pub fn begin(&self, way: &mut impl GoesOn) -> (Runs, Store<'static>) {
        let commits = graphs(&mut Store::new());
        let store = way.begin(&commits);
        (self.start(&store, commits[0].pin()), store)
    }
    /// The same in a repository that is there.
    #[allow(dead_code)]
    pub fn begin_again(&self, repo: &Repository) -> (Runs, Store<'static>) {
        let store = repo.load(Verify::OnRead).unwrap();
        let commits = graphs(&mut Store::new());
        let mut runs = self.start(&store, commits[0].pin());
        let mut own = repo.load(Verify::OnRead).unwrap();
        for _ in 0..4 {
            runs.observe(&mut own, vec![(PROMPT, 1.0)]).unwrap();
        }
        runs.settle(&own);
        (runs, own)
    }
    /// Compare after every call. Returns all that the last one shows.
    pub fn run(&self, way: &mut impl GoesOn, met: &mut Met) -> Seen {
        self.run_after(0, way, met)
    }
    /// The same once both were told so many ticks, so that a change can be far back.
    pub fn run_after(&self, ticks: u64, way: &mut impl GoesOn, met: &mut Met) -> Seen {
        let mut r = Random(self.seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
        let mut store = Store::new();
        let commits = graphs(&mut store);
        let bases: Vec<_> = commits.iter().map(Commit::pin).collect();
        let mut left = way.begin(&commits);
        let mut one = self.start(&store, bases[0]);
        let mut other = self.start(&left, bases[0]);
        for tick in 0..ticks {
            let values = vec![(PROMPT, r.number()), (WAITS, r.number())];
            let done = one.observe(&mut store, values.clone());
            assert_eq!(done, other.observe(&mut left, values), "tick {tick}");
        }
        if let Some(next) = (ticks > 0)
            .then(|| way.go_on(&mut other, &mut left))
            .flatten()
        {
            (other, left) = next;
        }
        for number in 0..self.calls + AFTER {
            let is_over = number >= self.calls;
            let call = match is_over {
                false => Call::any(&mut r, one.session().ticks(), &bases, self.extra),
                true => Call {
                    choice: 11,
                    ..Call::any(&mut r, 1, &bases, &[])
                },
            };
            let at = || format!("seed {} call {number} {call:?}", self.seed);
            let done = call.to(&mut one, &mut store, self.extra);
            let same = call.to(&mut other, &mut left, self.extra);
            assert_eq!(done, same, "{}", at());
            met.calls += 1;
            met.refused += usize::from(done.is_err());
            let is_deep = call.changes_the_past() && 2 * call.tick < one.session().ticks();
            met.deep += usize::from(is_deep && done.is_ok());
            met.learned += done.map_or(0, |commits| commits.len());
            // The first one always knows everything, so it says what is right.
            one.settle(&store);
            let right = seen(one.session());
            match r.next(4) {
                // What nobody asked for stays in doubt over the next save.
                0 | 1 if !is_over => {}
                2 if !is_over => {
                    let ticks = one.session().ticks().max(1);
                    let (tick, node) = (r.next(ticks), 1 + r.next(NODES));
                    assert_eq!(
                        one.demand(&store, tick, node),
                        other.demand(&left, tick, node),
                        "{}",
                        at()
                    );
                }
                _ => {
                    other.settle(&left);
                    if way.leaves_lost() {
                        other.bring_back(&left);
                        seen(other.session()).assert_same_but_unknown(&right, &at);
                    } else {
                        assert!(seen(other.session()) == right, "{}", at());
                    }
                }
            }
            let before = seen(other.session());
            before.assert_part_of(&right, &at);
            if is_over {
                continue;
            }
            if let Some((next, store)) = way.go_on(&mut other, &mut left) {
                (other, left) = (next, store);
                let now = seen(other.session());
                now.assert_part_of(&right, &at);
                before.assert_told_in(&now, &right, &at);
                met.interrupted += 1;
                met.lossy += usize::from(now != before);
                met.lost += usize::from(before.is_lost_in(&now));
                met.indexed += usize::from(other.session().is_indexed());
            }
        }
        seen(one.session())
    }
}
