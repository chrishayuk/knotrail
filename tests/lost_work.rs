#![cfg(all(feature = "compute", feature = "sqlite"))]
//! What was lost with a stop is restored apart. So one session that never stops and one
//! that is saved and opened now and then spend the same logical work, and the same
//! bound refuses both.
mod indexed;
#[path = "saved/scratch.rs"]
mod scratch;
#[path = "saved/shelf.rs"]
mod shelf;

use indexed::*;
use knotrail::{compute::*, ordered2::*, Id, Pin};
use scratch::Scratch;
use shelf::Shelf;
use std::collections::BTreeSet;

const NAME: &str = "main";
struct Numbers;
impl Codec for Numbers {
    type Value = u64;
    fn version(&self) -> Pin {
        [1; 32]
    }
    fn encode(&self, value: &u64) -> Vec<u8> {
        value.to_le_bytes().to_vec()
    }
    fn decode(&self, bytes: &[u8]) -> Option<u64> {
        Some(u64::from_le_bytes(bytes.try_into().ok()?))
    }
}
/// What a call may take.
#[derive(Clone, Copy, Debug)]
enum Most {
    Operations(u64),
    Reads(u64),
    Bytes(u64),
    /// In one pass, by [`Options::operations`].
    InOnePass(usize),
}
/// Nothing meets this one. Without any, a change can stop early and take less.
const AMPLE: Most = Most::Operations(1 << 40);
fn bound(session: &mut Session<Desk>, most: Most) {
    session.change_options(|options| {
        options.operations = LIMITS.operations;
        let mut logical = Work::UNLIMITED;
        logical.operations = 1 << 40;
        match most {
            Most::Operations(n) => logical.operations = n,
            Most::Reads(n) => logical.reads = n,
            Most::Bytes(n) => logical.bytes = n,
            Most::InOnePass(n) => options.operations = n,
        }
        options.budget.logical = logical;
    });
}

// ---- The smallest cases ----

/// An occurrence that reads others so many ticks earlier.
fn reads(id: Id, uses: &[(Id, u64)]) -> [Edit; 2] {
    let wires = (id * 10..).zip(uses);
    let row = wires.map(|(edge, (target, delay))| wire(edge, *target, *delay, false));
    [put(id, [0, 0], 0, false), Edit::SetRow(id, row.collect())]
}
/// Two sessions of two ticks: one that goes on, and one that was opened and has lost
/// all.
fn twins(edits: &[[Edit; 2]], options: Options) -> (Store<'static>, Pin, [Session<Desk>; 2]) {
    let mut store = Store::new();
    let tip = build(&mut store, &[], &edits.concat());
    let graph = Graph::open(&store, tip).unwrap();
    let mut one = Session::new(Desk::default(), &graph, options.clone()).unwrap();
    for tick in 0..2 {
        one.observe(&graph, [(1, tick)]).unwrap();
    }
    one.settle(&graph).unwrap();
    let scratch = Scratch::new();
    let shelf = Shelf::open(&scratch.0.join("graph"), Numbers, 0);
    shelf.save(NAME, &store, &mut one).unwrap();
    let other = shelf.resume(NAME, Desk::default(), &store, options);
    let other = other.unwrap().unwrap();
    (store, tip, [one, other])
}
/// 2 reads 1, one tick earlier, and 3 stands alone.
fn pair_and_one(evaluation: Evaluation) -> (Store<'static>, Pin, [Session<Desk>; 2]) {
    let edits = [reads(1, &[]), reads(2, &[(1, 1)]), reads(3, &[])];
    let options = Options {
        evaluation,
        ..LIMITS
    };
    twins(&edits, options)
}
#[test]
fn the_first_tick_after_opening_does_not_pay_for_what_is_lost() {
    let (store, tip, both) = pair_and_one(Evaluation::Eager);
    let graph = Graph::open(&store, tip).unwrap();
    let [one, other] = both.map(|mut session| {
        bound(&mut session, Most::Operations(2));
        let done = session.observe(&graph, [(1, 7)]).map(|_| ());
        // The new tick has all its results, as in every eager session.
        let values = [1, 2, 3].map(|id| session.value(2, id).copied());
        assert!(values.iter().all(Option::is_some));
        (done, values, session.spent())
    });
    assert_eq!((&one.0, one.1), (&Ok(()), other.1));
    assert_eq!(one.0, other.0);
    assert_eq!(one.2.logical, other.2.logical);
    assert!(other.2.restoring.operations > 0);
}
#[test]
fn what_is_needed_only_to_restore_is_not_paid_for() {
    let (store, tip, both) = pair_and_one(Evaluation::OnDemand);
    let graph = Graph::open(&store, tip).unwrap();
    let [one, other] = both.map(|mut session| {
        session.release(&graph, 1).unwrap();
        bound(&mut session, Most::Operations(0));
        let done = session.demand(&graph, 1, [2]).map(|_| ());
        let (value, spent) = (session.value(1, 2).copied(), session.spent());
        // What 2 reads was given up, and stays so.
        assert_eq!(session.status(0, 1), None);
        let refused = session.demand(&graph, 0, [1]).map(|_| ());
        let expected = Refusal::Budget(Measure::Logical, Resource::Operations);
        assert_eq!(refused, Err(expected));
        (done, value, spent)
    });
    assert_eq!((&one.0, one.1), (&Ok(()), other.1));
    assert_eq!(one.0, other.0);
    assert_eq!(one.2.logical, other.2.logical);
    assert_eq!(other.2.restoring.operations, 2);
}

/// 3 is lost and reads 2, which was given up with the 1 below it. So was a chain that
/// begins at 4 and reads 2 as well, and has to be computed after a correction. On top
/// one occurrence reads both ways. Whichever way comes to 2 first, the call pays for it.
#[test]
fn what_the_call_needs_too_is_paid_for_whoever_needed_it_first() {
    const LONGEST: u64 = 7;
    for (schedule, length) in [Schedule::Waves, Schedule::OneByOne]
        .into_iter()
        .flat_map(|schedule| (0..=LONGEST).map(move |length| (schedule, length)))
    {
        let top = 5 + length;
        let mut edits = vec![reads(1, &[]), reads(2, &[(1, 0)])];
        edits.extend([reads(3, &[(2, 1)]), reads(4, &[(2, 1)])]);
        edits.extend((5..top).map(|id| reads(id, &[(id - 1, 0)])));
        edits.push(reads(top, &[(3, 0), (top - 1, 0)]));
        let options = Options {
            evaluation: Evaluation::OnDemand,
            schedule,
            ..LIMITS
        };
        // All but the lost one.
        let needed = top - 1;
        for most in 0..=needed {
            for most in [Most::Operations(most), Most::InOnePass(most as usize)] {
                let at = format!("{schedule:?} {length} {most:?}");
                let (store, tip, both) = twins(&edits, options.clone());
                let graph = Graph::open(&store, tip).unwrap();
                let [one, other] = both.map(|mut session| {
                    session.release(&graph, 1).unwrap();
                    session.intervene(&graph, 1, 4, Some(5)).unwrap();
                    session.intervene(&graph, 1, 4, None).unwrap();
                    bound(&mut session, most);
                    let done = session.demand(&graph, 1, [top]).map(|_| ());
                    (done, session.spent().logical)
                });
                assert_eq!(one.0, other.0, "{at}");
                let is_enough = matches!(most, Most::Operations(n) if n == needed)
                    || matches!(most, Most::InOnePass(n) if n as u64 == needed);
                assert_eq!(one.0.is_ok(), is_enough, "{at}");
                assert!(!is_enough || one.1 == other.1, "{at}");
            }
        }
    }
}

// ---- Random histories ----

/// How often something was met that this is about.
#[derive(Debug, Default)]
struct Met {
    restored: usize,
    refused: usize,
    released: usize,
    lost: usize,
    opened: usize,
}
type Call<'c> = dyn Fn(&mut Session<Desk>) -> Result<(), Refusal<()>> + 'c;
/// One never stops, the other is saved and opened again now and then.
struct Pair {
    one: Session<Desk>,
    other: Session<Desk>,
    is_opened: bool,
}
impl Pair {
    fn each(&mut self) -> [&mut Session<Desk>; 2] {
        [&mut self.one, &mut self.other]
    }
    /// Returns whether the call was accepted.
    fn call(&mut self, most: Most, met: &mut Met, at: &str, run: &Call) -> bool {
        let [one, other] = self.each().map(|session| {
            bound(session, most);
            let done = run(session);
            bound(session, AMPLE);
            (done, session.spent())
        });
        assert_eq!(one.0, other.0, "{at}");
        // What a refused call had spent before depends on the order of its passes.
        if one.0.is_ok() {
            assert_eq!(one.1.logical, other.1.logical, "{at}");
        }
        met.restored += usize::from(other.1.restoring.operations > 0);
        met.refused += usize::from(one.0.is_err());
        one.0.is_ok()
    }
    /// Whatever is not lost is the same.
    fn compare(&self, ever: &BTreeSet<Id>, met: &mut Met, at: &str) {
        assert_eq!(self.one.revision(), self.other.revision(), "{at}");
        let ticks = 0..self.one.ticks();
        for (tick, id) in ticks.flat_map(|tick| ever.iter().map(move |id| (tick, *id))) {
            if self.other.status(tick, id) == Some(Status::Lost) {
                met.lost += 1;
                continue;
            }
            let seen = |session: &Session<Desk>| {
                let status = format!("{:?}", session.status(tick, id));
                (
                    status,
                    session.cause(tick, id),
                    session.provenance(tick, id),
                )
            };
            assert_eq!(seen(&self.one), seen(&self.other), "{at}: {id} at {tick}");
        }
    }
}
fn ids_of(store: &Store<'_>, commit: Pin) -> Vec<Id> {
    let graph = Graph::open(store, commit).unwrap();
    graph.nodes().unwrap().iter().map(|node| node.id).collect()
}
fn follow(seed: u64, room: u64, met: &mut Met) {
    let (mut random, mut store) = (Random(seed), Store::new());
    let mut tip = build(&mut store, &[], &first(&mut random));
    let index = {
        let graph = Graph::open(&store, tip).unwrap();
        DeclaredIndex::build(&Desk::default(), &graph).unwrap()
    };
    let index = index.admit(&mut store).unwrap();
    let options = Options {
        index: (!seed.is_multiple_of(3)).then_some(index),
        evaluation: match seed % 4 {
            0 => Evaluation::Eager,
            _ => Evaluation::OnDemand,
        },
        schedule: match seed % 5 {
            0 => Schedule::OneByOne,
            _ => Schedule::Waves,
        },
        ..LIMITS
    };
    let new = || {
        let graph = Graph::open(&store, tip).unwrap();
        let mut session = Session::new(Desk::default(), &graph, options.clone()).unwrap();
        bound(&mut session, AMPLE);
        session
    };
    let mut pair = Pair {
        one: new(),
        other: new(),
        is_opened: false,
    };
    let mut ever = BTreeSet::from_iter(ids_of(&store, tip));
    let mut given = BTreeSet::new();
    let scratch = Scratch::new();
    let shelf = Shelf::open(&scratch.0.join("graph"), Numbers, room);
    for step in 0..60 {
        let ids = ids_of(&store, tip);
        let id = ids[random.draw() as usize % ids.len()];
        let ticks = pair.one.ticks();
        let tick = random.draw() % ticks.max(1);
        let kind = random.draw() % if ticks == 0 { 1 } else { 16 };
        let value = Some(random.draw() % 9).filter(|value| *value > 2);
        let before = random.draw() % (ticks + 2);
        let few = random.draw() % 60;
        let most = match random.draw() % 12 {
            0 => Most::Operations(few),
            1 => Most::Reads(few),
            2 => Most::Bytes(8 * few),
            3 => Most::InOnePass(few as usize),
            _ => AMPLE,
        };
        let next = match kind {
            3..=5 => {
                let graph = Graph::open(&store, tip).unwrap();
                let edits = edits(&mut random, &graph, &given);
                build(&mut store, &[tip], &edits)
            }
            _ => tip,
        };
        let graph = Graph::open(&store, tip).unwrap();
        let after = Graph::open(&store, next).unwrap();
        ever.extend(ids_of(&store, next));
        let at = format!(
            "seed {seed} room {room} step {step} kind {kind}: {id} at {tick}, {before}, {most:?}"
        );
        let mut both = |run: &Call| pair.call(most, met, &at, run);
        match kind {
            0..=2 => {
                given.insert(id);
                both(&|s| s.observe(&graph, [(id, 3 + tick % 4)]).map(|_| ()));
            }
            3 => _ = both(&|s| s.probe(|p| p.revise(&after).map(|_| ()))),
            4 | 5 => {
                let from = if kind == 4 { 0 } else { tick };
                if both(&|s| s.revise_from(&after, from, None).map(|_| ())) {
                    tip = next;
                }
            }
            6 => {
                given.insert(id);
                both(&|s| s.intervene(&graph, tick, id, value).map(|_| ()));
            }
            7 => _ = both(&|s| s.withdraw(&graph, tick, id).map(|_| ())),
            8..=11 => _ = both(&|s| s.demand(&graph, tick, [id]).map(|_| ())),
            12 => _ = both(&|s| s.settle(&graph).map(|_| ())),
            13 => _ = both(&|s| s.probe(|p| p.observe(&graph, [(id, 5)]).map(|_| ()))),
            _ => {
                met.released += usize::from(pair.is_opened);
                for session in pair.each() {
                    session.release(&graph, before).unwrap();
                }
            }
        }
        pair.compare(&ever, met, &at);
        if pair.one.ticks() == 0 || random.draw() % 4 > 0 {
            continue;
        }
        // What was in doubt at the save cannot be told from what was lost.
        let graph = Graph::open(&store, tip).unwrap();
        for session in pair.each() {
            session.settle(&graph).unwrap();
        }
        shelf.save(NAME, &store, &mut pair.other).unwrap();
        if random.draw() % 5 > 0 {
            let opened = shelf.resume(NAME, Desk::default(), &store, options.clone());
            pair.other = opened.unwrap().unwrap();
            bound(&mut pair.other, AMPLE);
            pair.is_opened = true;
            met.opened += 1;
        }
    }
    let graph = Graph::open(&store, tip).unwrap();
    for session in pair.each() {
        session.settle(&graph).unwrap();
    }
    pair.compare(&ever, met, "at the end");
}
fn follow_all(seeds: std::ops::Range<u64>) {
    /// Nothing fits, some results do, most do, and all do.
    const ROOMS: [u64; 4] = [0, 2000, 20_000, 1 << 24];
    let mut met = Met::default();
    for (seed, room) in seeds.flat_map(|seed| ROOMS.map(|room| (seed, room))) {
        follow(seed, room, &mut met);
    }
    println!("{met:?}");
    let Met {
        restored,
        refused,
        released,
        lost,
        opened,
    } = met;
    assert!([restored, refused, released, lost, opened]
        .iter()
        .all(|met| *met > 20));
}
#[test]
fn a_stop_changes_no_logical_work_and_no_refusal() {
    follow_all(1..13);
}
#[test]
#[ignore = "takes minutes"]
fn a_stop_changes_no_logical_work_and_no_refusal_in_many_histories() {
    follow_all(1..121);
}
