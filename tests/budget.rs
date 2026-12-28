#![cfg(all(feature = "compute", feature = "sqlite"))]
//! Bounds and stops. A refused call must leave everything as it was wherever
//! it ends, and what a caller may do must not depend on what is cached.
#[path = "saved/shelf.rs"]
mod shelf;

#[path = "budgets/world.rs"]
mod world;

use knotrail::{compute::*, ordered2::*, Pin};
use shelf::Shelf;
use std::{
    env, fs,
    path::PathBuf,
    process,
    sync::atomic::{AtomicU64, Ordering::Relaxed},
};

use world::{Outcome, *};

#[test]
fn a_call_can_stop_at_every_point_and_then_be_repeated() {
    let mut stops = 0;
    for workers in [1, 3] {
        let limits = Options { workers, ..LIMITS };
        for (index, step) in STEPS.into_iter().enumerate() {
            let mut whole = World::before(limits.clone(), index);
            whole.take(step).unwrap();
            // The same world is stopped again and again, so nothing may add up.
            let mut world = World::before(limits.clone(), index);
            let before = world.seen();
            for asked in 0.. {
                let stop = Some(after(asked));
                world.e.change_options(|o| {
                    o.budget = Budget {
                        stop,
                        ..Budget::UNLIMITED
                    }
                });
                match world.take(step) {
                    Ok(()) => break,
                    Err(refusal) => assert_eq!(refusal, Refusal::Stopped),
                }
                assert!(world.seen() == before, "{step:?} after {asked}");
                stops += 1;
            }
            assert!(world.seen() == whole.seen());
            let (retried, whole) = (world.spent(), whole.spent());
            assert_eq!(retried.logical, whole.logical);
            assert!(retried.physical.operations <= whole.physical.operations);
        }
    }
    assert!(stops > 500, "{stops}");
}
/// Every bound below the given one that can make a difference.
fn smaller(resource: Resource, needed: u64) -> impl Iterator<Item = u64> {
    let step = match resource {
        Resource::Bytes => size_of::<f64>(),
        _ => 1,
    };
    (0..needed).step_by(step)
}
#[test]
fn a_call_ends_at_every_smaller_budget_and_fits_the_exact_one() {
    let mut refusals = 0;
    for (index, step) in STEPS.into_iter().enumerate() {
        let mut whole = World::before(LIMITS, index);
        whole.take(step).unwrap();
        let (seen, mut spent) = (whole.seen(), whole.spent());
        let before = World::before(LIMITS, index).seen();
        for measure in [Measure::Logical, Measure::Physical] {
            for resource in RESOURCES {
                let needed = *field(measured(&mut spent, measure), resource);
                for most in smaller(resource, needed) {
                    let mut world = World::before(LIMITS, index);
                    world
                        .e
                        .change_options(|o| o.budget = only(measure, resource, most));
                    let refusal = world.take(step).unwrap_err();
                    assert_eq!(refusal, Refusal::Budget(measure, resource));
                    assert!(world.seen() == before, "{step:?} {resource:?} {most}");
                    let spent = *field(measured(&mut world.spent(), measure), resource);
                    assert!(spent <= most);

                    world.e.change_options(|o| o.budget = Budget::UNLIMITED);
                    world.take(step).unwrap();
                    assert!(world.seen() == seen);
                    assert_eq!(world.spent().logical, whole.spent().logical);
                    refusals += 1;
                }
                let mut world = World::before(LIMITS, index);
                world
                    .e
                    .change_options(|o| o.budget = only(measure, resource, needed));
                world.take(step).unwrap();
                assert!(world.seen() == seen);
            }
        }
    }
    assert!(refusals > 1000, "{refusals}");
}
#[test]
fn caches_and_workers_change_physical_work_only() {
    let forgetful = Options {
        remembered: 0,
        ..LIMITS
    };
    let busy = Options {
        workers: 4,
        ..LIMITS
    };
    let mut saved = 0;
    for (index, step) in STEPS.into_iter().enumerate() {
        let spend = |limits| {
            let mut world = World::before(limits, index);
            world.take(step).unwrap();
            world.spent()
        };
        let (cached, plain, busy) = (spend(LIMITS), spend(forgetful.clone()), spend(busy.clone()));
        assert_eq!(cached.logical, plain.logical, "{step:?}");
        assert_eq!(cached, busy);
        saved += plain.physical.operations - cached.physical.operations;
        for resource in RESOURCES {
            let needed = *field(&mut cached.logical.clone(), resource);
            for most in smaller(resource, needed + 1) {
                let refuse = |limits| {
                    let mut world = World::before(limits, index);
                    world
                        .e
                        .change_options(|o| o.budget = only(Measure::Logical, resource, most));
                    (world.take(step), world.spent().logical)
                };
                assert_eq!(refuse(LIMITS), refuse(forgetful.clone()), "{step:?} {most}");
            }
        }
    }
    assert!(saved > 0);
}
struct Bits;
impl Codec for Bits {
    type Value = f64;
    fn version(&self) -> Pin {
        knotrail::pin(b"binary64, little endian")
    }
    fn encode(&self, v: &f64) -> Vec<u8> {
        v.to_bits().to_le_bytes().to_vec()
    }
    fn decode(&self, bytes: &[u8]) -> Option<f64> {
        Some(f64::from_bits(u64::from_le_bytes(bytes.try_into().ok()?)))
    }
}
/// How much room there is for results, and what is lost of them before opening.
const LOSSES: [(u64, &str); 5] = [
    (1 << 20, ""),
    (
        1 << 20,
        "UPDATE knotrail_result SET value=x'00' WHERE number%2=0",
    ),
    (1 << 20, "DELETE FROM knotrail_placed WHERE node%2=0"),
    (600, ""),
    (0, ""),
];
struct Room(PathBuf);
impl Room {
    fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let n = NEXT.fetch_add(1, Relaxed);
        let dir = env::temp_dir().join(format!("knotrail-same-{}-{n}", process::id()));
        fs::create_dir(&dir).unwrap();
        Self(dir)
    }
    fn lose(&self, sql: &str) {
        let db = rusqlite::Connection::open(self.0.join("graph")).unwrap();
        db.execute_batch(sql).unwrap();
    }
}
impl Drop for Room {
    fn drop(&mut self) {
        _ = fs::remove_dir_all(&self.0);
    }
}
/// The bound that this call needs, and those that are one short of it.
fn bounds(logical: Work) -> impl Iterator<Item = Budget> {
    let short = RESOURCES.into_iter().filter_map(move |resource| {
        let most = field(&mut { logical }, resource).checked_sub(1)?;
        Some(only(Measure::Logical, resource, most))
    });
    short.chain([Budget {
        logical,
        ..Budget::UNLIMITED
    }])
}
/// Once an opened one is settled, every call costs what it costs without a stop, and
/// is refused under the same logical bounds, whatever was lost.
#[test]
fn after_the_first_settle_an_opened_evolution_is_refused_as_if_it_never_stopped() {
    const NAME: &str = "main";
    for (index, (room, loss)) in (0..STEPS.len()).flat_map(|i| LOSSES.map(|loss| (i, loss))) {
        let what = format!("step {index}, {room} bytes, {loss}");
        let [mut one, mut other] = [(); 2].map(|()| World::before(LIMITS, index));
        let dir = Room::new();
        let open = || Shelf::open(&dir.0.join("graph"), Bits, room);
        open()
            .save_evolution(NAME, &other.store, &mut other.e)
            .unwrap();
        dir.lose(loss);
        let opened = open().resume_evolution(NAME, Toy::default(), &mut other.store, LIMITS);
        other.e = opened.unwrap().unwrap();
        other.e.settle(&other.store).unwrap();
        for step in &STEPS[index..] {
            let mut trial = World::before(LIMITS, index);
            for before in &STEPS[index..] {
                trial.take(*before).unwrap();
                if std::ptr::eq(before, step) {
                    break;
                }
            }
            let mut last = Ok(());
            for budget in bounds(trial.spent().logical) {
                let [first, second] = [&mut one, &mut other].map(|world| {
                    world.e.change_options(|o| o.budget = budget.clone());
                    world.take(*step)
                });
                assert_eq!(first, second, "{what}, {step:?}, {budget:?}");
                last = first;
            }
            assert_eq!(last, Ok(()), "the exact bound is enough");
            assert_eq!(
                one.spent().logical,
                other.spent().logical,
                "{what}, {step:?}"
            );
            assert_eq!(one.seen().0, other.seen().0, "{what}, {step:?}");
        }
    }
}
#[test]
fn after_the_first_settle_an_opened_session_is_refused_as_if_it_never_stopped() {
    const NAME: &str = "main";
    let world = World::new(LIMITS);
    let store = &world.store;
    let graphs = world.bases.map(|pin| Graph::open(store, pin).unwrap());
    let take = |s: &mut Session<Toy>, step: Step| take(s, &graphs, step);
    let before = |steps: usize| session_before(LIMITS, &graphs, steps);
    for (index, (room, loss)) in (0..STEPS.len()).flat_map(|i| LOSSES.map(|loss| (i, loss))) {
        let what = format!("step {index}, {room} bytes, {loss}");
        let (mut one, mut saved) = (before(index), before(index));
        let dir = Room::new();
        let open = || Shelf::open(&dir.0.join("graph"), Bits, room);
        open().save(NAME, store, &mut saved).unwrap();
        dir.lose(loss);
        let opened = open().resume(NAME, Toy::default(), store, LIMITS);
        let mut other = opened.unwrap().unwrap();
        let tip = Graph::open(store, other.revision()).unwrap();
        other.settle(&tip).unwrap();
        for (at, step) in STEPS.iter().enumerate().skip(index) {
            let mut last = Ok(());
            for budget in bounds(before(at + 1).spent().logical) {
                let [first, second] = [&mut one, &mut other].map(|s| {
                    s.change_options(|o| o.budget = budget.clone());
                    take(s, *step)
                });
                assert_eq!(first, second, "{what}, {step:?}, {budget:?}");
                last = first;
            }
            assert_eq!(last, Ok(()), "the exact bound is enough");
            assert_eq!(
                one.spent().logical,
                other.spent().logical,
                "{what}, {step:?}"
            );
            for (tick, id) in (0..one.ticks()).flat_map(|t| (1..=NODES).map(move |id| (t, id))) {
                let of = |s: &Session<Toy>| (s.cause(tick, id), s.provenance(tick, id));
                assert_eq!(of(&one), of(&other), "{what}, {step:?}");
                assert_eq!(
                    one.status(tick, id),
                    other.status(tick, id),
                    "{what}, {step:?}"
                );
            }
        }
    }
}
#[test]
fn what_a_limit_dropped_is_no_logical_work_of_a_call() {
    const NAME: &str = "main";
    let mut store = Store::new();
    let base = build(&mut store, &edits());
    let graph = Graph::open(&store, base).unwrap();
    let dir = env::temp_dir().join(format!("knotrail-budget-{}", process::id()));
    fs::create_dir(&dir).unwrap();
    let spend = |room| {
        let mut s = Session::new(Toy::default(), &graph, LIMITS).unwrap();
        s.observe(&graph, [(1, 1.0), (2, 2.0)]).unwrap();
        s.observe(&graph, []).unwrap();
        let file = dir.join(format!("{room}"));
        let shelf = Shelf::open(&file, Bits, room);
        shelf.save(NAME, &store, &mut s).unwrap();
        let resumed = shelf.resume(NAME, Toy::default(), &store, LIMITS);
        let mut resumed = resumed.unwrap().unwrap();
        resumed.settle(&graph).unwrap();
        resumed.spent()
    };
    let (full, empty) = (spend(1 << 20), spend(0));
    fs::remove_dir_all(&dir).unwrap();
    // What was settled holds. The rest is brought back, which is counted apart, so
    // that an opened session is refused where one that never stopped is.
    assert_eq!(
        (full.logical, full.restoring, full.physical.operations),
        (Work::default(), Work::default(), 0)
    );
    assert_eq!(empty.logical, Work::default());
    assert_eq!(empty.restoring.operations, 2 * NODES);
    assert!(empty.physical.operations > 0);
}
/// Occurrences in a chain in which each reads the one before.
fn chain(length: u64) -> Vec<Edit> {
    let mut edits = vec![node(1, GIVEN)];
    for id in 2..=length {
        edits.push(node(id, SUM));
        edits.push(Edit::SetRow(id, vec![wire(id, id - 1, READS, 0, 1.0)]));
    }
    edits
}
#[test]
fn a_whole_wake_up_shares_one_budget() {
    const LENGTH: u64 = 10;
    let mut store = Store::new();
    let base = build(&mut store, &chain(LENGTH));
    let graph = Graph::open(&store, base).unwrap();
    let mut s = Session::new(Toy::default(), &graph, LIMITS).unwrap();
    s.observe(&graph, []).unwrap();
    // Everything was asked and nothing ran.
    let waiting = s.spent();
    assert_eq!(waiting.logical.operations, LENGTH);
    assert_eq!(waiting.logical.cost, 0);
    assert_eq!(waiting.physical.operations, 0);

    s.change_options(|o| o.budget = only(Measure::Logical, Resource::Operations, LENGTH - 1));
    let refusal = s.observe(&graph, [(1, 4.0)]).unwrap_err();
    assert_eq!(
        refusal,
        Refusal::Budget(Measure::Logical, Resource::Operations)
    );
    assert_eq!(s.ticks(), 1);
    s.change_options(|o| o.budget = only(Measure::Logical, Resource::Operations, LENGTH));
    s.observe(&graph, [(1, 4.0)]).unwrap();
    assert_eq!(s.value(1, LENGTH), Some(&4.0));
    let woken = s.spent();
    let expected = Work {
        operations: LENGTH,
        reads: LENGTH - 1,
        cost: COST * (LENGTH - 1),
        bytes: 8 * LENGTH,
        edits: 0,
    };
    assert_eq!(woken.logical, expected);
    // Each link is seen from its target and in its row to find what to wake,
    // and then twice more, before and after its target has a result.
    let reads = 4 * expected.reads;
    assert_eq!(woken.physical.reads, reads);
    assert_eq!(
        Work {
            reads: expected.reads,
            ..woken.physical
        },
        expected
    );
}
#[test]
fn proposed_edits_count_once_an_editor_has_a_result() {
    let mut world = World::new(LIMITS);
    let mut edits = vec![];
    for step in &STEPS[..3] {
        world.take(*step).unwrap();
        let spent = world.spent();
        assert_eq!(spent.logical.edits, spent.physical.edits);
        edits.push(spent.logical.edits);
    }
    // It waits for the second source at first.
    assert_eq!(edits, [0, 1, 1]);
}
#[test]
fn changes_taken_back_are_counted() {
    let mut world = World::before(LIMITS, 4);
    world
        .e
        .change_options(|o| o.budget = only(Measure::Logical, Resource::Edits, 0));
    world.take(STEPS[4]).unwrap_err();
    assert!(world.spent().undone > 0);
    world.e.change_options(|o| o.budget = Budget::UNLIMITED);
    world.take(STEPS[4]).unwrap();
    assert_eq!(world.spent().undone, 0);
}
#[test]
fn uses_that_are_not_read_still_count() {
    let mut store = Store::new();
    let row = vec![
        wire(1, 1, READS, 0, 1.0),
        wire(2, 1, OFFERS, 0, 2.0),
        wire(3, 1, OFFERS, 0, 0.5),
    ];
    let edits = [node(1, GIVEN), node(2, PICK), Edit::SetRow(2, row)];
    let base = build(&mut store, &edits);
    let graph = Graph::open(&store, base).unwrap();
    let mut s = Session::new(Toy::default(), &graph, LIMITS).unwrap();
    s.observe(&graph, [(1, 1.0)]).unwrap();
    assert_eq!(s.value(0, 2), Some(&3.0));
    assert_eq!(s.spent().logical.reads, 3);
    // To find the reader: three uses of the target and the reader's row. Then
    // the row twice, since the first look only finds that the target is needed,
    // and the one candidate that was selected.
    assert_eq!(s.spent().physical.reads, 3 + 3 + 3 + 3 + 1);
}
#[test]
fn work_that_does_not_fit_never_starts() {
    let mut store = Store::new();
    let base = build(&mut store, &chain(2));
    let graph = Graph::open(&store, base).unwrap();
    let mut s = Session::new(Toy::default(), &graph, LIMITS).unwrap();
    s.change_options(|o| o.budget = only(Measure::Physical, Resource::Cost, COST - 1));
    s.observe(&graph, [(1, 1.0)]).unwrap_err();
    // Only the source ran, which costs nothing.
    assert_eq!(s.operations().runs.load(Relaxed), 1);
}
#[test]
fn a_running_operation_can_notice_the_stop() {
    let mut store = Store::new();
    let base = build(&mut store, &[node(1, ENDLESS)]);
    let graph = Graph::open(&store, base).unwrap();
    let mut s = Session::new(Toy::default(), &graph, LIMITS).unwrap();
    s.change_options(|o| {
        o.budget = Budget {
            stop: Some(after(100)),
            ..Budget::UNLIMITED
        }
    });
    // It returned a result, which must not be kept.
    assert_eq!(s.observe(&graph, []).unwrap_err(), Refusal::Stopped);
    assert_eq!(s.operations().runs.load(Relaxed), 1);
    assert_eq!(s.ticks(), 0);
}
#[test]
fn comparing_commits_counts_and_can_be_refused() {
    let mut store = Store::new();
    let base = build(&mut store, &chain(3000));
    let next = commit(&store, &[base], &[Edit::RemoveEdge(1500)]).unwrap();
    let next = next.admit(&mut store).unwrap();
    let open = |pin| Graph::open(&store, pin).unwrap();
    let mut s = Session::new(Toy::default(), &open(base), LIMITS).unwrap();
    // Without a tick there is nothing to do but compare.
    s.revise(&open(next)).unwrap();
    let spent = s.spent();
    assert_eq!(spent.logical, Work::default());
    let reads = spent.physical.reads;
    // Two chunks of at most 128 uses each, whatever the size of the graph.
    assert!((1..=256).contains(&reads), "{reads}");

    // Going back also searches the use that returns for a delay.
    s.revise(&open(base)).unwrap();
    assert_eq!(s.spent().physical.reads, reads + 1);
    s.change_options(|o| o.budget = only(Measure::Physical, Resource::Reads, reads - 1));
    let refusal = s.revise(&open(next)).unwrap_err();
    assert_eq!(refusal, Refusal::Budget(Measure::Physical, Resource::Reads));
    assert_eq!(s.revision(), base);
    s.change_options(|o| o.budget = only(Measure::Physical, Resource::Reads, reads));
    s.revise(&open(next)).unwrap();
    assert_eq!(s.revision(), next);
}
#[test]
fn deriving_saved_graphs_again_can_be_bounded_and_repeated() {
    const NAME: &str = "world";
    let dir = std::env::temp_dir().join(format!("knotrail-bounded-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let mut world = World::before(LIMITS, 4);
    let open = || Shelf::open(&dir.join("graph"), Bits, 0);
    open()
        .save_evolution(NAME, &world.store, &mut world.e)
        .unwrap();
    let resume = |budget| {
        let mut store = Store::new();
        build(&mut store, &edits());
        let options = Options { budget, ..LIMITS };
        open().resume_evolution(NAME, Toy::default(), &mut store, options)
    };
    let whole = resume(Budget::UNLIMITED).unwrap().unwrap();
    let Work {
        operations: whole,
        reads,
        ..
    } = whole.session().spent().physical;
    assert!(whole > 0);
    // Creating the session and deriving the graphs share one budget.
    let base = Graph::open(&world.store, world.e.session().revision_at(0).unwrap()).unwrap();
    let created = Session::new(Toy::default(), &base, LIMITS).unwrap();
    assert!(reads > created.spent().physical.reads && created.spent().physical.reads > 0);
    assert!(resume(only(Measure::Physical, Resource::Reads, reads)).is_ok());
    let refused = resume(only(Measure::Physical, Resource::Reads, reads - 1));
    let refusal = Refusal::Budget(Measure::Physical, Resource::Reads);
    assert!(matches!(refused, Err(Unopened::Refused(r)) if r == refusal));
    for most in 0..whole {
        let refused = resume(only(Measure::Physical, Resource::Operations, most));
        let refusal = Refusal::Budget(Measure::Physical, Resource::Operations);
        assert!(matches!(refused, Err(Unopened::Refused(r)) if r == refusal));
    }
    let exact = only(Measure::Physical, Resource::Operations, whole);
    let mut back = resume(exact).unwrap().unwrap();
    assert_eq!(back.session().revision(), world.e.session().revision());
    let mut store = world.store;
    // The bound stays until it is changed. A tick runs only what is new, so it
    // needs less than resuming did.
    assert_eq!(back.options().budget.physical.operations, whole);
    back.observe(&mut store, []).unwrap();
    // A tick is refused under every bound below what it needs.
    let expected = Refusal::Budget(Measure::Physical, Resource::Operations);
    let needed = (0..=whole).find(|most| {
        let bound = only(Measure::Physical, Resource::Operations, *most);
        back.change_options(|o| o.budget = bound);
        let refused = back.observe(&mut store, []).err();
        assert!(refused.as_ref().is_none_or(|refusal| *refusal == expected));
        refused.is_none()
    });
    let run = back.session().spent().physical.operations;
    assert!(run > 0 && needed == Some(run), "{needed:?}, {run}");
    back.change_options(|o| o.budget = Budget::UNLIMITED);
    back.settle(&store).unwrap();
    for _ in 0..3 {
        back.observe(&mut store, []).unwrap();
    }
    fs::remove_dir_all(&dir).unwrap();
}
#[test]
fn a_first_tick_can_stop_before_each_operation_that_it_lists() {
    let mut store = Store::new();
    let tip = build(&mut store, &edits());
    let graph = Graph::open(&store, tip).unwrap();
    let mut session = Session::new(Toy::default(), &graph, LIMITS).unwrap();
    for asked in 0..NODES {
        session.change_options(|o| {
            o.budget = Budget {
                stop: Some(after(asked)),
                ..Budget::UNLIMITED
            }
        });
        let refusal = session.observe(&graph, []).unwrap_err();
        assert_eq!(refusal, Refusal::Stopped);
        // It had not gone on to look for what reads them.
        assert_eq!(session.spent(), Spent::default(), "after {asked}");
    }
}
#[test]
fn creating_a_session_can_be_bounded_and_stopped() {
    let mut store = Store::new();
    let tip = build(&mut store, &edits());
    let graph = Graph::open(&store, tip).unwrap();
    let create = |budget| Session::new(Toy::default(), &graph, Options { budget, ..LIMITS });
    let (_, uses) = graph.counts().unwrap();
    let whole = create(Budget::UNLIMITED).unwrap().spent().physical;
    assert_eq!(whole.reads, uses);
    for most in 0..uses {
        let refusal = create(only(Measure::Physical, Resource::Reads, most)).err();
        let expected = Refusal::Budget(Measure::Physical, Resource::Reads);
        assert_eq!(refusal, Some(expected));
    }
    let exact = only(Measure::Physical, Resource::Reads, uses);
    // The budget stays in force for the calls that follow.
    let mut session = create(exact.clone()).unwrap();
    session.observe(&graph, []).unwrap_err();
    session.change_options(|o| o.budget = Budget::UNLIMITED);
    session.observe(&graph, []).unwrap();
    for asked in 0..NODES {
        let stop = Some(after(asked));
        let stopped = create(Budget {
            stop,
            ..Budget::UNLIMITED
        });
        assert_eq!(stopped.err(), Some(Refusal::Stopped));
    }
}
/// The editors are found while it is created, and learn as they would without
/// a budget.
#[test]
fn creating_an_evolution_can_be_bounded_and_stopped() {
    let mut store = Store::new();
    let tip = build(&mut store, &edits());
    let graph = Graph::open(&store, tip).unwrap();
    let create = |budget| Evolution::new(Toy::default(), &graph, Options { budget, ..LIMITS });
    let (_, uses) = graph.counts().unwrap();
    let whole = create(Budget::UNLIMITED).unwrap();
    assert_eq!(whole.session().spent().physical.reads, uses);
    for most in 0..uses {
        let refusal = create(only(Measure::Physical, Resource::Reads, most)).err();
        let expected = Refusal::Budget(Measure::Physical, Resource::Reads);
        assert_eq!(refusal, Some(expected));
    }
    for asked in 0..NODES {
        let stop = Some(after(asked));
        let stopped = create(Budget {
            stop,
            ..Budget::UNLIMITED
        });
        assert_eq!(stopped.err(), Some(Refusal::Stopped));
    }
    let bounded = create(only(Measure::Physical, Resource::Reads, uses)).unwrap();
    let ends = [whole, bounded].map(|mut e| {
        // The budget that it was created under holds until it is changed.
        let is_bounded = e.session().options().budget.physical.reads == uses;
        let first = e.observe(&mut store, [(1, 1.0), (2, 2.0)]);
        assert_eq!(first.is_err(), is_bounded);
        e.change_options(|o| o.budget = Budget::UNLIMITED);
        if is_bounded {
            e.observe(&mut store, [(1, 1.0), (2, 2.0)]).unwrap();
        }
        e.observe(&mut store, [(1, 3.0)]).unwrap();
        let s = e.session();
        let causes: Vec<_> = (1..=NODES).map(|id| s.cause(1, id)).collect();
        assert_ne!(s.revision(), tip);
        (s.revision(), causes)
    });
    assert_eq!(ends[0], ends[1]);
}
#[test]
fn resuming_can_stop_at_every_point_and_then_be_repeated() {
    const NAME: &str = "session";
    const TICKS: u64 = 5;
    let dir = env::temp_dir().join(format!("knotrail-resuming-{}", process::id()));
    fs::create_dir(&dir).unwrap();
    let mut store = Store::new();
    let tip = build(&mut store, &edits());
    let graph = Graph::open(&store, tip).unwrap();
    let mut session = Session::new(Toy::default(), &graph, LIMITS).unwrap();
    for tick in 0..TICKS {
        session.observe(&graph, [(1, tick as f64)]).unwrap();
    }
    let shelf = Shelf::open(&dir.join("graph"), Bits, 1 << 20);
    shelf.save(NAME, &store, &mut session).unwrap();
    let mut stops = 0;
    let mut back = loop {
        let budget = Budget {
            stop: Some(after(stops)),
            ..Budget::UNLIMITED
        };
        match shelf.resume(NAME, Toy::default(), &store, Options { budget, ..LIMITS }) {
            Ok(session) => break session.unwrap(),
            Err(Unopened::Refused(refusal)) => assert_eq!(refusal, Refusal::Stopped),
            Err(other) => panic!("{other:?}"),
        }
        stops += 1;
    };
    // Before each tick and each row. Marking them all takes no walk of its own.
    assert!(stops >= TICKS + NODES, "{stops}");
    back.change_options(|o| o.budget = Budget::UNLIMITED);
    back.settle(&graph).unwrap();
    assert_eq!(back.ticks(), TICKS);
    for (tick, node) in (0..TICKS).flat_map(|t| (1..=NODES).map(move |n| (t, n))) {
        assert_eq!(back.value(tick, node), session.value(tick, node));
    }
    fs::remove_dir_all(&dir).unwrap();
}
/// Settle one that never stopped and an opened one under every bound that matters.
/// `is_told` is false where work was in doubt at the save and rows are gone. Then
/// nothing tells it from what was lost, and all of it only has to be restored.
fn settle_both(
    needed: Work,
    is_told: bool,
    what: &str,
    mut settle: impl FnMut(Budget) -> [(Outcome, Spent); 2],
) {
    let mut last = None;
    for budget in bounds(needed) {
        let [(first, one), (second, other)] = settle(budget.clone());
        if is_told {
            assert_eq!(first, second, "{what}, {budget:?}");
        } else {
            assert_eq!(second, Ok(()), "{what}, {budget:?}");
            assert_eq!(other.logical, Work::default(), "{what}, {budget:?}");
        }
        last = Some((first, one, other));
    }
    let (first, one, other) = last.unwrap();
    assert_eq!(first, Ok(()), "the exact bound is enough: {what}");
    assert!(!is_told || one.logical == other.logical, "{what}");
}
/// The first settle after opening is refused at the same logical point as without a
/// stop, whatever fits and whatever is lost, if nothing was in doubt at the save or
/// every row is there.
#[test]
fn the_first_settle_after_opening_is_refused_as_if_it_never_stopped() {
    const NAME: &str = "main";
    let world = World::new(LIMITS);
    let graphs = world
        .bases
        .map(|pin| Graph::open(&world.store, pin).unwrap());
    let mut untold = [0, 0];
    for (evaluation, is_settled) in [
        (Evaluation::Eager, true),
        (Evaluation::OnDemand, true),
        (Evaluation::OnDemand, false),
    ] {
        let limits = Options {
            evaluation,
            ..LIMITS
        };
        for (index, (room, loss)) in (0..STEPS.len()).flat_map(|i| LOSSES.map(|loss| (i, loss))) {
            let what = format!("{evaluation:?} {is_settled} step {index}, {room} bytes, {loss}");
            let dir = Room::new();
            let open = || Shelf::open(&dir.0.join("graph"), Bits, room);
            let before = || {
                let mut world = World::before(limits.clone(), index);
                if is_settled {
                    world.e.settle(&world.store).unwrap();
                }
                world
            };
            let (mut one, mut other, mut trial) = (before(), before(), before());
            trial.e.settle(&trial.store).unwrap();
            let saved = open().save_evolution(NAME, &other.store, &mut other.e);
            saved.unwrap();
            dir.lose(loss);
            let store = &mut other.store;
            let opened = open().resume_evolution(NAME, Toy::default(), store, limits.clone());
            other.e = opened.unwrap().unwrap();
            let is_told = is_settled || !has_lost(other.e.session());
            untold[0] += usize::from(!is_told);
            settle_both(trial.spent().logical, is_told, &what, |budget| {
                [&mut one, &mut other].map(|world| {
                    world.e.change_options(|o| o.budget = budget.clone());
                    let done = world.e.settle(&world.store).map(|_| ());
                    (done, world.spent())
                })
            });

            let dir = Room::new();
            let open = || Shelf::open(&dir.0.join("graph"), Bits, room);
            let before = || {
                let mut s = session_before(limits.clone(), &graphs, index);
                let tip = Graph::open(&world.store, s.revision()).unwrap();
                if is_settled {
                    s.settle(&tip).unwrap();
                } else if index > 0 {
                    // One result to lose, and all others in doubt.
                    s.demand(&tip, 0, [1]).unwrap();
                }
                (s, tip)
            };
            let ((mut one, tip), (mut saved, _), (mut trial, _)) = (before(), before(), before());
            trial.settle(&tip).unwrap();
            open().save(NAME, &world.store, &mut saved).unwrap();
            dir.lose(loss);
            let opened = open().resume(NAME, Toy::default(), &world.store, limits.clone());
            let mut other = opened.unwrap().unwrap();
            let is_told = is_settled || !has_lost(&other);
            untold[1] += usize::from(!is_told);
            settle_both(trial.spent().logical, is_told, &what, |budget| {
                [&mut one, &mut other].map(|s| {
                    s.change_options(|o| o.budget = budget.clone());
                    (s.settle(&tip).map(|_| ()), s.spent())
                })
            });
        }
    }
    assert!(untold.iter().all(|count| *count > 0), "{untold:?}");
}
/// Bringing back what a limit dropped has a bound that the caller sets, and says how
/// much it was.
#[test]
fn bringing_back_what_was_dropped_can_be_bounded() {
    const NAME: &str = "main";
    let open = |restoring| {
        let mut world = World::before(LIMITS, STEPS.len());
        let dir = Room::new();
        let shelf = Shelf::open(&dir.0.join("graph"), Bits, 0);
        let saved = shelf.save_evolution(NAME, &world.store, &mut world.e);
        saved.unwrap();
        let limits = Options {
            restoring,
            ..LIMITS
        };
        let opened = shelf.resume_evolution(NAME, Toy::default(), &mut world.store, limits);
        world.e = opened.unwrap().unwrap();
        world
    };
    let mut free = open(Work::UNLIMITED);
    free.e.settle(&free.store).unwrap();
    let needed = free.spent().restoring;
    assert!(needed.operations > 0);
    assert_eq!(free.spent().logical, Work::default());
    let none = Work {
        operations: 0,
        ..Work::UNLIMITED
    };
    let mut bound = open(none);
    let refused = bound.e.settle(&bound.store).map(|_| ()).unwrap_err();
    // It can do nothing at all, and says what it needs.
    let Refusal::NoProgress {
        measure,
        resource,
        needs,
        allowed,
        ..
    } = refused
    else {
        panic!("{refused:?}");
    };
    assert_eq!(
        (measure, resource),
        (Measure::Restoring, Resource::Operations)
    );
    assert!(needs.operations > 0 && allowed == none);
    assert_eq!(bound.spent().restoring.operations, 0);
}
