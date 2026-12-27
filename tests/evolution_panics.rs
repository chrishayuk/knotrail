#![cfg(feature = "compute")]
//! A panic in any call to the consumer leaves an evolution as it was, with the
//! graphs it has learned.
mod learning;

use knotrail::{compute::*, ordered2::*, snapshot::Pin};
use learning::{base, build, Blown, Toy, LEARNED, LIMITS, SOURCE};
use std::{
    panic::{catch_unwind, AssertUnwindSafe},
    sync::atomic::{AtomicU64, Ordering::Relaxed},
};

const NEVER: u64 = u64::MAX;
/// Whether uses depend on what came before a value, on the value alone, or both.
const MIXES: [u64; 3] = [0, u64::MAX, 0x9E37_79B9_7F4A_7C15];
/// The most that is declared at first.
const NODES: u64 = 8;
/// Sources, one of which decides what is learned.
const DECIDES: u64 = 1;
const OTHER: u64 = 2;
/// A learner does something else with each. The last makes a new learner, which
/// nobody has asked for edits yet.
const GIVEN: [f64; 5] = [0.375, 1.0, 0.75, 0.125, 0.5];

/// Learns like the example, and panics after a number of calls of any kind.
struct Fuse {
    toy: Toy,
    left: AtomicU64,
}
impl Fuse {
    fn new(values: u64) -> Self {
        Self {
            toy: Toy {
                values,
                ..Toy::default()
            },
            left: AtomicU64::new(NEVER),
        }
    }
    fn burn(&self) -> &Toy {
        let left = self.left.load(Relaxed);
        assert!(left > 0, "burnt");
        if left != NEVER {
            self.left.store(left - 1, Relaxed);
        }
        &self.toy
    }
}
impl Operations for Fuse {
    type Value = f64;
    type Error = Blown;
    fn version(&self) -> Pin {
        self.toy.version()
    }
    fn method(&self, node: &Occurrence<'_>) -> Option<Pin> {
        self.burn().method(node)
    }
    fn run(&self, call: Call<'_, f64>) -> Result<f64, Blown> {
        self.burn().run(call)
    }
    fn identity(&self, value: &f64) -> Pin {
        self.burn().identity(value)
    }
    fn delay(&self, edge: &Outgoing<'_>) -> u64 {
        self.burn().delay(edge)
    }
    fn is_candidate(&self, edge: &Outgoing<'_>) -> bool {
        self.burn().is_candidate(edge)
    }
    fn waits(&self, call: &Call<'_, f64>) -> Result<Vec<Wait>, Blown> {
        self.burn().waits(call)
    }
    fn accepts_pending(&self, edge: &Outgoing<'_>) -> bool {
        self.burn().accepts_pending(edge)
    }
    fn dependence(&self, edge: &Outgoing<'_>, target: &Occurrence<'_>) -> Dependence {
        self.burn().dependence(edge, target)
    }
    fn topics(&self, node: &Occurrence<'_>, _: &[Outgoing<'_>]) -> Vec<Topic> {
        self.burn();
        // The learned ones come and go.
        vec![Topic::new(node.record.label, &[])]
    }
    fn watches(&self, node: &Occurrence<'_>) -> Vec<Topic> {
        self.burn();
        match node.id % 2 {
            0 => vec![Topic::new(SOURCE, &[])],
            _ => vec![],
        }
    }
    fn cost(&self, call: &Call<'_, f64>) -> u64 {
        self.burn().cost(call)
    }
    fn size(&self, value: &f64) -> usize {
        self.burn().size(value)
    }
}
impl Evolve for Fuse {
    fn is_editor(&self, node: &Occurrence<'_>) -> bool {
        self.burn().is_editor(node)
    }
    fn edits(&self, node: &Occurrence<'_>, value: &f64) -> Vec<Edit> {
        self.burn().edits(node, value)
    }
}
/// The graph of every tick, and the bits, cause and provenance of every result.
#[derive(Debug, PartialEq)]
struct Seen {
    graphs: Vec<Option<Pin>>,
    /// What the last tick learned.
    tip: Pin,
    results: Vec<(Option<u64>, Option<Pin>, Option<Pin>)>,
}
fn seen<O: Operations<Value = f64>>(session: &Session<O>) -> Seen {
    let ids = || 0..=2 * LEARNED + NODES;
    let places = (0..session.ticks()).flat_map(|tick| ids().map(move |id| (tick, id)));
    let result = |(tick, id)| {
        let value = session.value(tick, id).map(|value| value.to_bits());
        (value, session.cause(tick, id), session.provenance(tick, id))
    };
    Seen {
        graphs: (0..session.ticks())
            .map(|tick| session.revision_at(tick))
            .collect(),
        tip: session.revision(),
        results: places.map(result).collect(),
    }
}
fn learned(store: &mut Store<'_>, values: u64) -> Evolution<Fuse> {
    let first = build(store, &[], &base(0.0));
    let graph = Graph::open(store, first).unwrap();
    let mut evolution = Evolution::new(Fuse::new(values), &graph, LIMITS).unwrap();
    for (decides, other) in GIVEN.iter().zip(GIVEN.iter().rev()) {
        evolution
            .observe(store, [(DECIDES, *decides), (OTHER, *other)])
            .unwrap();
    }
    evolution.intervene(store, 1, OTHER, Some(2.0)).unwrap();
    evolution
}
type Change = fn(&mut Evolution<Fuse>, &mut Store<'_>) -> Result<(), Refusal<Blown>>;

/// Each reaches learned graphs of later ticks.
const CHANGES: [(&str, Change); 7] = [
    ("observe", |e, s| e.observe(s, [(DECIDES, 1.5)]).map(drop)),
    ("intervene", |e, s| {
        e.intervene(s, 0, DECIDES, Some(3.0)).map(drop)
    }),
    ("take back", |e, s| e.intervene(s, 1, OTHER, None).map(drop)),
    ("withdraw", |e, s| e.withdraw(s, 2, DECIDES).map(drop)),
    ("rebase", |e, s| {
        let other = build(s, &[], &base(0.5));
        e.rebase(s, other).map(drop)
    }),
    ("probe", |e, s| {
        e.probe(|probe| {
            probe.intervene(s, 0, DECIDES, Some(3.0))?;
            probe.observe(s, [(DECIDES, 1.5)])?;
            Ok(())
        })
    }),
    ("check", |e, s| {
        assert!(e.check(s, 0..e.session().ticks())?.is_empty());
        Ok(())
    }),
];
#[test]
fn a_panic_anywhere_leaves_an_evolution_as_it_was() {
    let mut relearned = 0;
    for (values, (name, change)) in MIXES
        .iter()
        .flat_map(|mix| CHANGES.map(|change| (*mix, change)))
    {
        let mut store = Store::new();
        let mut untouched = learned(&mut store, values);
        let mut held = learned(&mut store, values);
        let before = seen(held.session());
        change(&mut untouched, &mut store).unwrap();
        let wanted = seen(untouched.session());
        let mut panics = 0;
        loop {
            held.session().operations().left.store(panics, Relaxed);
            let run = AssertUnwindSafe(|| change(&mut held, &mut store));
            let outcome = catch_unwind(run);
            held.session().operations().left.store(NEVER, Relaxed);
            if let Ok(outcome) = outcome {
                outcome.unwrap();
                break;
            }
            assert!(
                seen(held.session()) == before,
                "{name} after {panics} calls"
            );
            panics += 1;
        }
        assert!(panics > 20, "{name}: {panics}");
        assert!(seen(held.session()) == wanted, "{name}");
        relearned += usize::from(wanted.graphs[..5] != before.graphs[..5]);
        // What cannot be seen, such as who learns, is as it was too.
        for evolution in [&mut untouched, &mut held] {
            evolution.observe(&mut store, [(DECIDES, 0.625)]).unwrap();
            evolution
                .intervene(&mut store, 0, OTHER, Some(1.25))
                .unwrap();
        }
        assert!(seen(held.session()) == seen(untouched.session()), "{name}");
    }
    assert!(relearned >= 6, "{relearned}");
}
/// One that panicked again and again goes on to what one finds in a store where
/// nothing ever did.
#[test]
fn an_evolution_goes_on_after_panics_like_a_cold_run() {
    for values in MIXES {
        let mut store = Store::new();
        let mut held = learned(&mut store, values);
        for (tick, calls) in (5_u32..).zip([3, 17, 40, 71]) {
            let given = |tick| [(DECIDES, f64::from(tick) / 8.0)];
            held.session().operations().left.store(calls, Relaxed);
            let run = AssertUnwindSafe(|| held.observe(&mut store, given(tick)).map(drop));
            assert!(catch_unwind(run).is_err());
            held.session().operations().left.store(NEVER, Relaxed);
            held.observe(&mut store, given(tick)).unwrap();
            let mut fresh = Store::new();
            let mut cold = learned(&mut fresh, values);
            for tick in 5..=tick {
                cold.observe(&mut fresh, given(tick)).unwrap();
            }
            assert!(seen(held.session()) == seen(cold.session()), "tick {tick}");
        }
    }
}
