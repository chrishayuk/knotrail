#![cfg(feature = "compute")]
//! A limit on held ticks changes nothing in what relearned graphs are, how much a change of an
//! evolution restores, and what a probe names as its effects.
#[path = "learning/history.rs"]
#[allow(dead_code)]
mod history;
#[allow(dead_code)]
mod learning;
#[allow(dead_code)]
mod logged;
#[path = "random/xorshift_high.rs"]
mod random;

use history::mix;
use knotrail::{compute::*, ordered2::*, pin, Id, Pin};
use learning::{base, build, Toy, LIMITS};
use logged::{Bits, Pupil, LINEAGE, PROMPT};
use random::Random;

/// What holds and why.
type Said = (Option<f64>, Option<Pin>);
/// Ask for a checkpoint, hear that a result was wrong, learn all of it again and go on. Returns
/// the commits that each tick ran on, what the last ticks say, and the charges.
fn learned_again(seed: u64, held_ticks: u64) -> (Vec<Pin>, Vec<Said>, Vec<Work>) {
    let mut random = Random(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
    let mut store = Store::new();
    let first = build(&mut store, &[], &base(0.5));
    let options = Options {
        held_ticks,
        evaluation: [Evaluation::Eager, Evaluation::OnDemand][seed as usize % 2],
        ..LIMITS
    };
    let graph = Graph::open(&store, first).unwrap();
    let mut evolution = Evolution::new(Pupil::new(mix(seed)), &graph, options).unwrap();
    let mut observe = |evolution: &mut Evolution<Pupil>, store: &mut Store<'_>| {
        let given = [(PROMPT, random.number()), (PROMPT + 1, random.number())];
        evolution.observe(store, given).unwrap();
        (
            evolution.session().revision(),
            evolution.session().spent().logical,
        )
    };
    let (mut commits, mut charges): (Vec<_>, Vec<_>) =
        (0..8).map(|_| observe(&mut evolution, &mut store)).unzip();

    let (mut log, saved) = Log::of(LINEAGE, "learner", &Bits, evolution.session()).unwrap();
    evolution.hand_over(saved).unwrap();
    let checkpoint = evolution.checkpoint(&store, &Bits).unwrap();
    charges.push(evolution.session().spent().logical);
    evolution
        .hand_over(log.add(&Bits, evolution.session()).unwrap())
        .unwrap();
    log.attach(checkpoint).unwrap();
    let entry = log.entries().last().unwrap().number();
    let other = Pupil::new(mix(seed));
    let unlimited = Budget::UNLIMITED;
    let verified = log.verify_evolution(entry, other, &Bits, &mut store, LIMITS, unlimited);
    let mut receipt = verified.unwrap();
    receipt.finding = Some(Finding::Result { tick: 1, node: 5 });
    assert!(evolution.admit(&receipt).unwrap());
    assert_eq!(evolution.trust(), Trust::Doubtful);

    // What was given at the beginning was wrong, so the graphs can be others.
    let correction = (0, PROMPT, Amend::Replace(Some(0.625)));
    evolution.begin_again(&store, None, [correction]).unwrap();
    assert!(evolution.learn_again(&mut store).unwrap().is_complete());
    charges.push(evolution.session().spent().logical);
    evolution.complete().unwrap();
    commits.push(evolution.session().revision());
    for _ in 0..3 {
        let (commit, charge) = observe(&mut evolution, &mut store);
        commits.push(commit);
        charges.push(charge);
    }
    let last = evolution.session().ticks() - 1;
    evolution.demand(&store, last, 1..=8).unwrap();
    let session = evolution.session();
    let said = (1..=8).map(|id| (session.value(last, id).copied(), session.cause(last, id)));
    (commits, said.collect(), charges)
}

/// The checkpoint computes on graphs that are found to be wrong afterwards. Nothing of that
/// may be there when they are learned again.
#[test]
fn learning_again_begins_with_nothing_of_the_call_before() {
    for seed in 0..60 {
        let expected = learned_again(seed, u64::MAX);
        for held_ticks in [0, 2, 5] {
            assert_eq!(
                learned_again(seed, held_ticks),
                expected,
                "{seed} {held_ticks}"
            );
        }
    }
}

/// Counts from its last value, and a learner writes the count into a third occurrence.
struct Counts;
const COUNT: Id = 1;
const LEARNER: Id = 2;
const LEARNED: Id = 3;
const TICKS: u64 = 20;
fn body(label: &str, version: u64) -> Body {
    Body::new(label, version, &[]).unwrap()
}
fn reads(id: Id, target: Id, delay: u32) -> EdgeDecl {
    EdgeDecl {
        id,
        target,
        port: delay,
        weight: 1.0,
        body: body("READS", 1),
    }
}
impl Operations for Counts {
    type Value = u64;
    type Error = ();
    fn version(&self) -> Pin {
        [7; 32]
    }
    fn delay(&self, edge: &Outgoing<'_>) -> u64 {
        edge.port.into()
    }
    fn identity(&self, value: &u64) -> Pin {
        pin(&value.to_le_bytes())
    }
    fn run(&self, call: Call<'_, u64>) -> Result<u64, ()> {
        let read = call.inputs.iter().filter_map(|input| input.value());
        Ok(read.sum::<u64>() + call.node.record.origin)
    }
}
impl Evolve for Counts {
    fn is_editor(&self, node: &Occurrence<'_>) -> bool {
        node.id == LEARNER
    }
    fn edits(&self, _: &Occurrence<'_>, value: &u64) -> Vec<Edit> {
        vec![Edit::PutNode(LEARNED, body("Learned", value % 1000))]
    }
}
/// The call computes all of it and has no room for most. To learn what comes after a tick it
/// restores the count of that tick, and that is all. A limit that allows no more is enough.
#[test]
fn a_change_does_not_settle_again_what_it_has_computed() {
    let mut store = Store::new();
    let nodes = [(COUNT, "Count"), (LEARNER, "Learner"), (LEARNED, "Learned")];
    let mut edits: Vec<_> = nodes
        .map(|(id, label)| Edit::PutNode(id, body(label, 1)))
        .into();
    edits.push(Edit::SetRow(COUNT, vec![reads(10, COUNT, 1)]));
    edits.push(Edit::SetRow(LEARNER, vec![reads(20, COUNT, 0)]));
    edits.push(Edit::SetRow(LEARNED, vec![reads(30, COUNT, 0)]));
    let first = build(&mut store, &[], &edits);
    for held_ticks in [0, 3] {
        let graph = Graph::open(&store, first).unwrap();
        let options = Options {
            held_ticks,
            restoring: Work {
                operations: TICKS,
                ..Work::UNLIMITED
            },
            ..LIMITS
        };
        let mut evolution = Evolution::new(Counts, &graph, options).unwrap();
        for _ in 0..TICKS {
            evolution.observe(&mut store, []).unwrap();
        }
        let changed = evolution.intervene(&mut store, 0, COUNT, Some(100));
        assert_eq!(changed.unwrap().commits.len() as u64, TICKS);
        let session = evolution.session();
        assert_eq!(session.value(TICKS - 1, COUNT), Some(&(99 + TICKS)));
    }
}

/// Change something and add ticks in a probe. What the change reached is not held any more by
/// then, although the probe has it still.
#[test]
fn a_probe_names_no_effect_before_the_ticks_that_are_held() {
    let mut store = Store::new();
    let first = build(&mut store, &[], &base(0.5));
    let graph = Graph::open(&store, first).unwrap();
    let mut left_out = 0;
    for (held_ticks, more, back) in (0..6)
        .flat_map(|held| (0..5).flat_map(move |more| (0..4).map(move |back| (held, more, back))))
    {
        let [(all, _), (listed, from)] = [u64::MAX, held_ticks].map(|held_ticks| {
            let options = Options {
                held_ticks,
                ..LIMITS
            };
            let mut session = Session::new(Toy::new(0), &graph, options).unwrap();
            for tick in 0..12 {
                session
                    .observe(&graph, [(1, tick as f64), (2, 1.0)])
                    .unwrap();
            }
            let from = session.held_from() + more;
            let listed = session.probe(|probe| {
                probe.intervene(&graph, 11 - back, 1, Some(77.0)).unwrap();
                for _ in 0..more {
                    probe.observe(&graph, [(1, 5.0)]).unwrap();
                }
                let effects = probe.effects();
                let places = effects.iter().map(|effect| (effect.tick, effect.node));
                places.collect::<Vec<_>>()
            });
            (listed, from)
        });
        let expected: Vec<_> = all
            .iter()
            .copied()
            .filter(|(tick, _)| *tick >= from)
            .collect();
        assert_eq!(listed, expected, "{held_ticks} {more} {back}");
        left_out += all.len() - expected.len();
    }
    assert!(left_out > 100, "{left_out}");
}
