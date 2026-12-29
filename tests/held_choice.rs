#![cfg(feature = "compute")]
//! An evolution learns the same graphs with a limit on the ticks that it holds, if operations
//! choose what they read and the past is corrected.
//!
//! A choice can reach behind the window of a call, which then begins again. An editor whose
//! result was dropped by that passed for one that waits, and its edits were left out.
#[allow(dead_code)]
mod learning;
#[path = "random/xorshift_high.rs"]
mod random;

use knotrail::{compute::*, ordered2::*, Id, Pin};
use learning::{base, build, Blown, Toy, LEARNED, LIMITS};
use random::Random;

/// Learns like [`Toy`], and chooses a third of the uses by what the others say.
struct Chooses(Toy);
fn is_chosen(edge: Id) -> bool {
    edge % 3 == 1
}
impl Operations for Chooses {
    type Value = f64;
    type Error = Blown;
    fn version(&self) -> Pin {
        [9; 32]
    }
    fn delay(&self, edge: &Outgoing<'_>) -> u64 {
        self.0.delay(edge)
    }
    fn dependence(&self, edge: &Outgoing<'_>, node: &Occurrence<'_>) -> Dependence {
        self.0.dependence(edge, node)
    }
    fn identity(&self, value: &f64) -> Pin {
        self.0.identity(value)
    }
    fn is_candidate(&self, edge: &Outgoing<'_>) -> bool {
        is_chosen(edge.id)
    }
    fn select(&self, call: &Call<'_, f64>) -> Result<Vec<Id>, Blown> {
        let sum: f64 = call.inputs.iter().filter_map(|input| input.value()).sum();
        let pick = (sum.abs() * 8.0) as u64;
        let ids = call.inputs.iter().map(|input| input.edge.id);
        let is_picked = |id: &Id| is_chosen(*id) && (pick + id / 10).is_multiple_of(2);
        Ok(ids.filter(is_picked).collect())
    }
    /// One of two learned occurrences waits now and then, and so may its readers.
    fn waits(&self, call: &Call<'_, f64>) -> Result<Vec<Wait>, Blown> {
        let sum: f64 = call.inputs.iter().filter_map(|input| input.value()).sum();
        let waits = call.node.id >= LEARNED && (sum.abs() * 8.0) as u64 % 5 == 1;
        Ok(waits.then_some(Wait::Observation).into_iter().collect())
    }
    fn accepts_pending(&self, edge: &Outgoing<'_>) -> bool {
        edge.id.is_multiple_of(2)
    }
    fn run(&self, call: Call<'_, f64>) -> Result<f64, Blown> {
        self.0.run(call)
    }
}
impl Evolve for Chooses {
    fn is_editor(&self, node: &Occurrence<'_>) -> bool {
        self.0.is_editor(node)
    }
    fn edits(&self, node: &Occurrence<'_>, value: &f64) -> Vec<Edit> {
        self.0.edits(node, value)
    }
}
#[derive(Clone, Copy, Debug)]
enum Step {
    Observe(f64, f64),
    Replace(u64, Id, f64),
    Withdraw(u64, Id),
    Reinstate(u64, Id),
    /// Start from the other graph.
    Rebase,
}
use Step::*;

struct Learned {
    store: Store<'static>,
    e: Evolution<Chooses>,
    bases: [Pin; 2],
}
impl Learned {
    fn new(values: u64, options: Options) -> Self {
        let mut store = Store::new();
        let bases = [0.0, 0.25].map(|extra| build(&mut store, &[], &base(extra)));
        let ops = Chooses(Toy {
            values,
            ..Toy::default()
        });
        let e = Evolution::new(ops, &Graph::open(&store, bases[0]).unwrap(), options).unwrap();
        Self { store, e, bases }
    }
    fn take(&mut self, step: Step) -> Result<(), Refusal<Blown>> {
        let (e, store) = (&mut self.e, &mut self.store);
        let done = match step {
            Observe(one, two) => e.observe(store, [(1, one), (2, two)]),
            Replace(tick, node, value) => e.intervene(store, tick, node, Some(value)),
            Withdraw(tick, node) => e.withdraw(store, tick, node),
            Reinstate(tick, node) => e.reinstate(store, tick, node),
            Rebase => e.rebase(store, self.bases[1]),
        };
        done.map(|_| ())
    }
    /// The commit of every tick and of the one to come.
    fn commits(&self) -> Vec<Pin> {
        let session = self.e.session();
        let ran = (0..session.ticks()).map(|tick| session.revision_at(tick).unwrap());
        ran.chain([session.revision()]).collect()
    }
}
fn held(held_ticks: u64, evaluation: Evaluation) -> Options {
    Options {
        held_ticks,
        evaluation,
        ..LIMITS
    }
}
#[test]
fn an_editor_that_was_dropped_is_not_one_that_waits() {
    let steps = [
        Observe(0.375, 2.75),
        Observe(2.875, 1.625),
        Observe(2.75, 2.375),
        Observe(2.75, 0.375),
        Observe(0.0, 2.875),
        Observe(0.25, 1.75),
        Observe(1.0, 0.125),
        Withdraw(3, 1),
    ];
    let [free, limited] = [u64::MAX, 1].map(|held_ticks| {
        let mut learned = Learned::new(u64::MAX, held(held_ticks, Evaluation::Eager));
        for step in steps {
            learned.take(step).unwrap();
        }
        learned.commits()
    });
    assert_eq!(free, limited);
}
fn draw(random: &mut Random, ticks: u64) -> Step {
    let mut next = |most: u64| random.draw() % most;
    let [one, two] = [next(24), next(24)].map(|value| value as f64 / 8.0);
    let (tick, node, source) = (next(ticks.max(1)), 1 + next(8), 1 + next(2));
    match next(24) {
        _ if ticks == 0 => Observe(one, two),
        0..=14 => Observe(one, two),
        15..=18 => Replace(tick, node, one),
        19 | 20 => Withdraw(tick, source),
        21 | 22 => Reinstate(tick, source),
        _ => Rebase,
    }
}
#[test]
fn a_limit_on_ticks_changes_no_graph() {
    let mut corrections = 0;
    for seed in 1..=60u64 {
        let mixed = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15);
        let values = [0, u64::MAX, mixed][seed as usize % 3];
        for evaluation in [Evaluation::Eager, Evaluation::OnDemand] {
            let mut free = Learned::new(values, held(u64::MAX, evaluation));
            let limits = [1, 2, 3, 7];
            let mut limited = limits.map(|ticks| Learned::new(values, held(ticks, evaluation)));
            let mut random = Random(mixed);
            for _ in 0..24 {
                let step = draw(&mut random, free.e.session().ticks());
                let done = free.take(step);
                corrections += u64::from(done.is_ok() && !matches!(step, Observe(..)));
                for (ticks, one) in limits.iter().zip(&mut limited) {
                    let case = format!("seed {seed}, {evaluation:?}, held {ticks}, {step:?}");
                    assert_eq!(one.take(step), done, "{case}");
                    assert_eq!(one.commits(), free.commits(), "{case}");
                    let spent = [&*one, &free].map(|learned| learned.e.session().spent().logical);
                    assert!(done.is_err() || spent[0] == spent[1], "{case}: {spent:?}");
                }
            }
        }
    }
    assert!(corrections > 500, "{corrections}");
}
