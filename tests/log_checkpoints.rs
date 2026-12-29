#![cfg(feature = "compute")]
//! What goes on from a verified checkpoint is the evolution that never stopped,
//! in every answer and every refusal.
#[path = "learning/history.rs"]
#[allow(dead_code)]
mod history;
mod learning;
mod logged;
#[path = "random/xorshift_high.rs"]
mod random;
#[cfg(feature = "sqlite")]
#[path = "saved/scratch.rs"]
mod scratch;

use history::mix;
use knotrail::{compute::*, ordered2::*, pin, Pin};
use learning::{base, build, LEARNED, LIMITS};
use logged::{bring_back, kept::Kept, seen, Bits, Pupil, CALLS, LINEAGE, PROMPT, TOO_MUCH, WAITS};
use random::Random;
use std::{collections::BTreeSet, sync::atomic::Ordering::Relaxed};

const HISTORIES: u64 = 40;
/// Counts ticks, for itself alone.
const COUNTS: u64 = 3;
const LEARNERS: [u64; 2] = [4, 7];
const STEPS: usize = 60;

/// A store with these commits and nothing else.
fn store_with(store: &Store<'_>, pins: impl IntoIterator<Item = Pin>) -> Store<'static> {
    let mut fresh = Store::new();
    for pin in pins.into_iter().collect::<BTreeSet<_>>() {
        let packed = compact(store, &[pin], 1 << 20).unwrap();
        fresh
            .attach(packed.bytes().to_vec(), packed.pin(), Verify::Now)
            .unwrap();
    }
    fresh
}
fn commits(e: &Evolution<Pupil>) -> Vec<Pin> {
    let session = e.session();
    let ran = (0..session.ticks()).map(|tick| session.revision_at(tick).unwrap());
    ran.chain([session.revision()]).collect()
}
fn save(log: &mut Log, e: &mut Evolution<Pupil>) {
    let saved = log.add(&Bits, e.session()).unwrap();
    e.hand_over(saved).unwrap();
}
/// Make a checkpoint and save it. Returns the entry that names it.
fn mark(log: &mut Log, e: &mut Evolution<Pupil>, store: &Store<'_>) -> u64 {
    save(log, e);
    let checkpoint = e.checkpoint(store, &Bits).unwrap();
    save(log, e);
    let bytes = checkpoint.as_bytes().to_vec();
    let read = Checkpoint::read(bytes, checkpoint.digest()).unwrap();
    assert_eq!(read, checkpoint);
    log.attach(read).unwrap();
    log.entries().last().unwrap().number()
}
fn verify(log: &Log, entry: u64, store: &mut Store<'_>, values: u64) -> Receipt {
    let budget = Budget::UNLIMITED;
    let done = log.verify_evolution(entry, Pupil::new(values), &Bits, store, LIMITS, budget);
    let receipt = done.unwrap();
    assert_eq!(Receipt::decode(&receipt.encode()).unwrap(), receipt);
    receipt
}
fn go_on(log: &Log, store: &mut Store<'_>, values: u64) -> Evolution<Pupil> {
    let budget = Budget::UNLIMITED;
    let made = log.evolution(Pupil::new(values), &Bits, store, LIMITS, budget);
    made.unwrap()
}
/// One call, so that several evolutions can be told the same.
#[derive(Clone, Debug)]
enum Told {
    Observe(Vec<(u64, f64)>),
    Replace(u64, u64, Option<f64>),
    Withdraw(u64, u64),
    Reinstate(u64, u64),
    Rebase(Pin),
}
/// Do it with a limit on logical work. Returns the
/// new commits or the refusal.
fn tell(
    e: &mut Evolution<Pupil>,
    store: &mut Store<'_>,
    told: &Told,
    limit: u64,
) -> Result<Vec<Pin>, String> {
    e.change_options(|o| {
        let logical = &mut o.budget.logical;
        *match limit % 4 {
            0 => &mut logical.reads,
            1 => &mut logical.edits,
            _ => &mut logical.operations,
        } = limit;
    });
    let done = match told.clone() {
        Told::Observe(values) => e.observe(store, values),
        Told::Replace(tick, node, value) => e.intervene(store, tick, node, value),
        Told::Withdraw(tick, node) => e.withdraw(store, tick, node),
        Told::Reinstate(tick, node) => e.reinstate(store, tick, node),
        Told::Rebase(base) => e.rebase(store, base),
    };
    e.change_options(|o| o.budget = Budget::UNLIMITED);
    let done = done.map(|evolved| evolved.commits.iter().map(Commit::pin).collect());
    done.map_err(|refusal| format!("{refusal:?}"))
}
fn anything(r: &mut Random, ticks: u64, bases: &[Pin]) -> Told {
    let tick = r.next(ticks + 1);
    let node = match r.next(4) {
        0 => LEARNED + r.next(9),
        _ => 1 + r.next(8),
    };
    // Now and then something refuses what comes of it.
    let mut number = || match r.next(8) {
        0 => TOO_MUCH,
        _ => r.number(),
    };
    let (prompt, value) = (number(), number());
    let mut values = vec![(PROMPT, prompt)];
    if r.next(3) > 0 {
        values.push((WAITS, r.number()));
    }
    match r.next(24) {
        0..=14 => Told::Observe(values),
        15..=17 => Told::Replace(tick, node, Some(value)),
        18 => Told::Replace(tick, node, None),
        19 | 20 => Told::Withdraw(tick, PROMPT + r.next(2)),
        21 | 22 => Told::Reinstate(tick, PROMPT + r.next(2)),
        _ => Told::Rebase(bases[r.next(bases.len() as u64) as usize]),
    }
}
#[derive(Debug, Default)]
struct Met {
    from_checkpoint: usize,
    from_the_start: usize,
    /// Verified from an earlier checkpoint, and while the session went on.
    verified_on: usize,
    meanwhile: usize,
    void: usize,
    refused: usize,
    /// Changes to a tick before the checkpoint that a twin went on from.
    before: usize,
    /// Refused by both under a limit on logical work.
    bounded: usize,
    /// Calls that had to restore what was lost.
    restored: usize,
    /// Refused by another operation than the one that never stopped names.
    other_operation: usize,
    /// Rows of ticks from an earlier save.
    older_rows: usize,
    /// Lost results that somebody asked for.
    brought_back: usize,
}
#[test]
fn going_on_from_a_checkpoint_is_never_having_stopped() {
    let mut met = Met::default();
    for seed in 1..=HISTORIES {
        history_of(seed, &mut met);
    }
    println!("{met:?}");
    assert!(met.from_checkpoint > 100 && met.verified_on > 30, "{met:?}");
    assert!(met.meanwhile > 30 && met.void > 10, "{met:?}");
    assert!(met.refused > 50 && met.before > 30, "{met:?}");
    assert!(met.bounded > 50 && met.restored > 50, "{met:?}");
    assert!(met.brought_back > 1000, "{met:?}");
    assert!(
        met.older_rows > 20 || cfg!(not(feature = "sqlite")),
        "{met:?}"
    );
}
fn history_of(seed: u64, met: &mut Met) {
    let mut r = Random(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15));
    let values = mix(seed);
    let mut store = Store::new();
    let bases = [0.0, 0.25, 1.5].map(|extra| build(&mut store, &[], &base(extra)));
    let first = Graph::open(&store, bases[0]).unwrap();
    let mut e = Evolution::new(Pupil::new(values), &first, LIMITS).unwrap();
    // The same log in tables, where every tick has a row that names its commit.
    let mut kept = Kept::new();
    kept.save(&e);
    let (mut log, saved) = Log::of(LINEAGE, "pupil", &Bits, e.session()).unwrap();
    e.hand_over(saved).unwrap();
    let save = |log: &mut Log, kept: &mut Kept, e: &mut Evolution<Pupil>| {
        kept.save(e);
        save(log, e);
    };
    let mut twin: Option<(Evolution<Pupil>, Store<'static>, u64)> = None;
    let mut waiting: Vec<(Receipt, usize)> = vec![];
    for _ in 0..STEPS {
        let ticks = e.session().ticks();
        if ticks > 0 && r.next(5) == 0 {
            save(&mut log, &mut kept, &mut e);
            let checkpoint = e.checkpoint(&store, &Bits).unwrap();
            save(&mut log, &mut kept, &mut e);
            kept.keep(&checkpoint);
            log.attach(checkpoint).unwrap();
            let entry = log.entries().last().unwrap().number();
            let mut other = store_with(&store, commits(&e).into_iter().chain(bases));
            let receipt = verify(&kept.load(&log), entry, &mut other, values);
            assert_eq!(receipt.finding, None, "seed {seed}");
            met.verified_on += usize::from(receipt.from > 0);
            waiting.push((receipt, log.entries().len()));
        }
        if r.next(2) == 0 {
            for (receipt, then) in waiting.drain(..) {
                let mut all = e.session().checkpoints().iter();
                let is_void = all.find(|s| s.entry == receipt.entry).unwrap().is_void;
                match is_void {
                    true => assert_eq!(e.admit(&receipt), Err(Unadmitted::Void)),
                    false => {
                        assert_eq!(e.admit(&receipt), Ok(true));
                        // Once more says nothing new.
                        let (unsaved, before) = (e.session().unsaved(), e.session().last_save());
                        assert_eq!(e.admit(&receipt), Ok(false));
                        assert_eq!(e.session().unsaved(), unsaved);
                        assert_eq!(e.session().last_save(), before);
                    }
                }
                met.void += usize::from(is_void);
                save(&mut log, &mut kept, &mut e);
                met.meanwhile += usize::from(!is_void && log.entries().len() > then + 1);
            }
        }
        if r.next(4) == 0 {
            // Nothing tells the other one what was still in doubt here.
            e.settle(&store).unwrap();
            save(&mut log, &mut kept, &mut e);
            assert_eq!(log.standings().unwrap(), e.session().checkpoints());
            let mut other = store_with(&store, commits(&e).into_iter().chain(bases));
            let mut standings = log.standings().unwrap().into_iter().rev();
            let start = standings.find(Standing::has_authority);
            *match start {
                Some(_) => &mut met.from_checkpoint,
                None => &mut met.from_the_start,
            } += 1;
            let made = go_on(&kept.load(&log), &mut other, values);
            if r.next(3) == 0 {
                // Rows of an earlier save count as missing.
                let (older, rows) = kept.load_with_older_rows(&log);
                go_on(&older, &mut other, values);
                met.older_rows += rows;
            }
            twin = Some((made, other, start.map_or(0, |start| start.ticks)));
        }
        let told = anything(&mut r, ticks, &bases);
        let limit = if r.next(3) == 0 { r.next(60) } else { u64::MAX };
        let done = tell(&mut e, &mut store, &told, limit);
        met.refused += usize::from(done.is_err());
        if let Some((twin, other, start)) = &mut twin {
            let same = tell(twin, other, &told, limit);
            // If several operations refuse, the one asked first is named, and that
            // depends on what is in doubt.
            let is_operation = |done: &Result<_, String>| {
                let refused = done.as_ref().err();
                refused.is_some_and(|e| e.starts_with("Operation"))
            };
            let is_other = same != done && is_operation(&same) && is_operation(&done);
            met.other_operation += usize::from(is_other);
            assert!(
                same == done || is_other,
                "seed {seed} {told:?} {limit}: {same:?} and not {done:?}"
            );
            let (spent, is) = (twin.session().spent(), e.session().spent());
            if done.is_ok() {
                assert_eq!(spent.logical, is.logical, "seed {seed} {told:?}");
            }
            met.bounded += usize::from(limit < u64::MAX && done.is_err());
            met.restored += usize::from(spent.restoring.operations > 0);
            assert_eq!(is.restoring, Work::default());
            if let Told::Replace(tick, ..) | Told::Withdraw(tick, _) = &told {
                met.before += usize::from(done.is_ok() && tick < start);
            }
            twin.settle(other).unwrap();
            e.settle(&store).unwrap();
            only_the_past_is_lost(twin, &e, *start);
            // Now and then somebody asks for all of it.
            if r.next(2) == 0 {
                met.brought_back += bring_back(twin, other);
                assert!(
                    seen(twin.session()) == seen(e.session()),
                    "seed {seed} {told:?}"
                );
            }
        }
    }
}
/// Whatever the one that never stopped has is here too, or says that it is lost,
/// and that only before the checkpoint.
fn only_the_past_is_lost(twin: &Evolution<Pupil>, e: &Evolution<Pupil>, start: u64) {
    let (twin, e) = (twin.session(), e.session());
    for tick in 0..e.ticks() {
        for id in 0..2 * LEARNED + 9 {
            match twin.status(tick, id) {
                Some(Status::Lost) => {
                    assert!(tick < start && e.status(tick, id).is_some(), "{tick} {id}");
                    let is = (twin.value(tick, id), twin.cause(tick, id));
                    assert_eq!((is, twin.provenance(tick, id)), ((None, None), None));
                }
                status => {
                    assert_eq!(status, e.status(tick, id), "{tick} {id}");
                    assert_eq!(twin.cause(tick, id), e.cause(tick, id));
                    assert_eq!(twin.provenance(tick, id), e.provenance(tick, id));
                }
            }
        }
    }
}

/// One checkpoint behind every single call of a history in which learning,
/// waiting and reads of earlier ticks happen all the time. Whatever is told after
/// it, somebody who goes on from it answers alike.
#[test]
fn a_checkpoint_can_stand_anywhere() {
    let first = |tick: u64| vec![(PROMPT, [0.375, 1.0, 0.75, 0.25][tick as usize % 4])];
    let mut calls: Vec<Told> = (0..10)
        .map(|tick| {
            let mut values = first(tick);
            // The other source waits at every third tick.
            if tick % 3 > 0 {
                values.push((WAITS, 1.0 + tick as f64));
            }
            Told::Observe(values)
        })
        .collect();
    // Reaches ticks before most of the checkpoints.
    calls.push(Told::Replace(2, 5, Some(1.5)));
    calls.push(Told::Observe(first(1)));
    calls.push(Told::Withdraw(8, PROMPT));
    calls.push(Told::Replace(1, WAITS, Some(TOO_MUCH)));
    calls.push(Told::Reinstate(8, PROMPT));
    calls.push(Told::Observe(first(2)));
    let (mut before_learning, mut after_learning, mut waiting) = (0, 0, 0);
    for at in 1..calls.len() {
        let mut store = Store::new();
        let bases = [build(&mut store, &[], &base(0.0))];
        let graph = Graph::open(&store, bases[0]).unwrap();
        let mut e = Evolution::new(Pupil::default(), &graph, LIMITS).unwrap();
        let (mut log, saved) = Log::of(LINEAGE, "pupil", &Bits, e.session()).unwrap();
        e.hand_over(saved).unwrap();
        for told in &calls[..at] {
            _ = tell(&mut e, &mut store, told, u64::MAX);
        }
        let entry = mark(&mut log, &mut e, &store);
        let receipt = verify(&log, entry, &mut store_with(&store, bases), 0);
        assert_eq!(receipt.finding, None, "behind call {at}");
        e.admit(&receipt).unwrap();
        save(&mut log, &mut e);

        let mut other = store_with(&store, commits(&e).into_iter().chain(bases));
        let mut twin = go_on(&log, &mut other, 0);
        let last = e.session().ticks() - 1;
        let waits = |s: &Session<Pupil>| matches!(s.status(last, WAITS), Some(Status::Pending(_)));
        // It stands there right after opening, before anything was computed.
        assert_eq!(waits(twin.session()), waits(e.session()));
        waiting += usize::from(waits(e.session()));
        let ran = e.session().revision_at(last);
        after_learning += usize::from(ran != Some(e.session().revision()));
        for (after, told) in calls[at..].iter().enumerate() {
            let tip = e.session().revision();
            let done = tell(&mut e, &mut store, told, u64::MAX);
            let same = tell(&mut twin, &mut other, told, u64::MAX);
            assert_eq!(same, done, "{at} {told:?}");
            before_learning += usize::from(after == 0 && tip != e.session().revision());
            twin.settle(&other).unwrap();
            e.settle(&store).unwrap();
            only_the_past_is_lost(&twin, &e, last + 1);
        }
        bring_back(&mut twin, &other);
        assert!(seen(twin.session()) == seen(e.session()), "{at}");
    }
    println!("learned after {before_learning} and before {after_learning}, waiting {waiting}");
    assert!(before_learning > 3 && after_learning > 3 && waiting > 2);
}
/// Somebody made up a log whose checkpoint has a tick that nobody observed, with all digests
/// right. To verify it is refused. The number of the last tick would be one below zero.
#[test]
fn a_checkpoint_before_the_first_tick_is_refused() {
    let mut store = Store::new();
    let first = build(&mut store, &[], &base(0.0));
    let graph = Graph::open(&store, first).unwrap();
    let mut e = Evolution::new(Pupil::default(), &graph, LIMITS).unwrap();
    let (mut log, saved) = Log::of(LINEAGE, "pupil", &Bits, e.session()).unwrap();
    e.hand_over(saved).unwrap();
    e.observe(&mut store, [(PROMPT, 1.0), (WAITS, 1.0)])
        .unwrap();
    save(&mut log, &mut e);
    let checkpoint = e.checkpoint(&store, &Bits).unwrap();
    save(&mut log, &mut e);

    let [begin, observed, named] = log.entries() else {
        panic!("{log:?}")
    };
    assert_eq!(observed.kind(), Kind::Observe);
    // It stands right behind the beginning now, and the entry with it.
    let mut stands = checkpoint.as_bytes().to_vec();
    stands[..8].copy_from_slice(&0u64.to_le_bytes());
    stands[8..40].copy_from_slice(&begin.digest());
    let digest = pin(&[&b"knotrail.checkpoint.4"[..], &stands].concat());
    let mut entry = named.as_bytes().to_vec();
    entry[..8].copy_from_slice(&1u64.to_le_bytes());
    let at = entry.windows(32).position(|w| w == checkpoint.digest());
    entry[at.unwrap()..][..32].copy_from_slice(&digest);
    let sealed = pin(&[&b"knotrail.log.4"[..], &begin.digest(), &entry].concat());
    let begin = (begin.as_bytes().to_vec(), begin.digest());
    let mut forged = Log::read([begin, (entry, sealed)]).unwrap();
    forged
        .attach(Checkpoint::read(stands, digest).unwrap())
        .unwrap();

    let ops = Pupil::default();
    let done = forged.verify_evolution(1, ops, &Bits, &mut store, LIMITS, Budget::UNLIMITED);
    let refused = done.map_err(|why| format!("{why:?}"));
    assert!(
        matches!(&refused, Err(why) if why.contains("Missing")),
        "{refused:?}"
    );
}
#[test]
fn a_refuted_checkpoint_takes_those_confirmed_from_it_along() {
    let mut store = Store::new();
    let first = build(&mut store, &[], &base(0.0));
    let graph = Graph::open(&store, first).unwrap();
    let mut e = Evolution::new(Pupil::default(), &graph, LIMITS).unwrap();
    let (mut log, saved) = Log::of(LINEAGE, "pupil", &Bits, e.session()).unwrap();
    e.hand_over(saved).unwrap();
    let mut entries = vec![];
    for value in [1.0, 0.75, 0.375] {
        e.observe(&mut store, [(PROMPT, value), (WAITS, 1.0)])
            .unwrap();
        let entry = mark(&mut log, &mut e, &store);
        let receipt = verify(&log, entry, &mut store_with(&store, [first]), 0);
        // The commits of the one before are not there, so this starts at the
        // beginning.
        assert_eq!(receipt.from, 0);
        let receipt = verify(&log, entry, &mut store, 0);
        assert_eq!(receipt.from, entries.last().copied().unwrap_or(0));
        e.admit(&receipt).unwrap();
        save(&mut log, &mut e);
        entries.push(entry);
    }
    let authority = |e: &Evolution<Pupil>| -> Vec<bool> {
        let all = e.session().checkpoints().iter();
        all.map(Standing::has_authority).collect()
    };
    assert_eq!(authority(&e), [true; 3]);

    let mut receipt = verify(&log, entries[0], &mut store, 0);
    receipt.finding = Some(Finding::Result { tick: 0, node: 5 });
    let mut unknown = receipt.clone();
    unknown.checkpoint = [1; 32];
    assert_eq!(e.admit(&unknown), Err(Unadmitted::Unknown));
    let before = seen(e.session());
    assert_eq!(e.admit(&receipt), Ok(true));
    // What was held there is given up and computed again.
    assert!(e.session().value(0, 5).is_none());
    save(&mut log, &mut e);
    assert_eq!(log.standings().unwrap(), e.session().checkpoints());
    assert_eq!(authority(&e), [false; 3]);
    e.settle(&store).unwrap();
    assert!(seen(e.session()) == before);
    // The last one counts again once somebody verified it from the beginning.
    let receipt = verify(&log, entries[2], &mut store, 0);
    assert_eq!((receipt.finding, receipt.from), (None, 0));
    assert_eq!(e.admit(&receipt), Ok(true));
    assert_eq!(authority(&e), [false, false, true]);
}
/// What was learned from a wrong result is wrong too. So once a difference was found,
/// a change is refused until every graph was learned again, and does not only follow what
/// it reaches.
#[test]
fn after_a_difference_later_graphs_are_learned_again() {
    for is_refuted in [false, true] {
        let mut store = Store::new();
        let first = build(&mut store, &[], &base(0.0));
        let graph = Graph::open(&store, first).unwrap();
        let mut e = Evolution::new(Pupil::default(), &graph, LIMITS).unwrap();
        let (mut log, saved) = Log::of(LINEAGE, "pupil", &Bits, e.session()).unwrap();
        e.hand_over(saved).unwrap();
        for value in [1.0, 0.75, 0.375, 0.5] {
            e.observe(&mut store, [(PROMPT, value), (WAITS, 1.0)])
                .unwrap();
        }
        let entry = mark(&mut log, &mut e, &store);
        let mut receipt = verify(&log, entry, &mut store, 0);
        if is_refuted {
            receipt.finding = Some(Finding::Result { tick: 0, node: 5 });
        }
        e.admit(&receipt).unwrap();
        e.change_options(|o| {
            o.remembered = 0;
            o.evaluation = Evaluation::OnDemand;
        });
        e.release(&store, 4).unwrap();
        // No learner reads this one.
        let changed = e.intervene(&mut store, 0, COUNTS, Some(1.0));
        if is_refuted {
            assert_eq!(changed.unwrap_err(), Refusal::Doubtful);
            let amend = [(0, COUNTS, Amend::Replace(Some(1.0)))];
            e.begin_again(&store, None, amend).unwrap();
            assert!(e.learn_again(&mut store).unwrap().is_complete());
            e.complete().unwrap();
            assert_eq!(e.trust(), Trust::Unquestioned);
        } else {
            changed.unwrap();
        }
        let is_learned = |tick| {
            let mut learners = LEARNERS.iter();
            learners.all(|id| e.session().value(tick, *id).is_some())
        };
        assert_eq!([1, 2, 3].map(is_learned), [is_refuted; 3]);
    }
}
#[test]
fn a_receipt_that_starts_from_a_refuted_checkpoint_says_nothing() {
    for late in [None, Some(Finding::Result { tick: 1, node: 5 })] {
        let mut store = Store::new();
        let first = build(&mut store, &[], &base(0.0));
        let graph = Graph::open(&store, first).unwrap();
        let mut e = Evolution::new(Pupil::default(), &graph, LIMITS).unwrap();
        let (mut log, saved) = Log::of(LINEAGE, "pupil", &Bits, e.session()).unwrap();
        e.hand_over(saved).unwrap();
        let mut receipts = vec![];
        for value in [1.0, 0.75] {
            e.observe(&mut store, [(PROMPT, value), (WAITS, 1.0)])
                .unwrap();
            let entry = mark(&mut log, &mut e, &store);
            receipts.push(verify(&log, entry, &mut store, 0));
            if value == 1.0 {
                e.admit(&receipts[0]).unwrap();
                save(&mut log, &mut e);
            }
        }
        let [mut refuting, mut second]: [Receipt; 2] = receipts.try_into().unwrap();
        assert_eq!((second.from, second.finding), (refuting.entry, None));
        // The first is found different while somebody verifies the second from it.
        refuting.finding = Some(Finding::Result { tick: 0, node: 5 });
        assert_eq!(e.admit(&refuting), Ok(true));
        second.finding = late;
        let before = e.session().checkpoints().to_vec();
        assert_eq!(e.admit(&second), Err(Unadmitted::Unfounded));
        assert_eq!(e.session().checkpoints(), before);
        // From the beginning it can still be verified.
        let whole = verify(&log, second.entry, &mut store_with(&store, [first]), 0);
        assert_eq!((whole.from, whole.finding), (0, None));
        let mut nowhere = whole.clone();
        nowhere.from = second.entry;
        assert_eq!(e.admit(&nowhere), Err(Unadmitted::Unfounded));
        assert_eq!(e.admit(&whole), Ok(true));
        assert!(e.session().checkpoints()[1].has_authority());
        save(&mut log, &mut e);
        assert_eq!(log.standings().unwrap(), e.session().checkpoints());
    }
}
/// A session whose graphs the caller chose, and an honest look at a checkpoint
/// that is wrong, which is an honest one seen by somebody who is not.
#[test]
fn a_session_goes_on_from_its_checkpoint_and_a_wrong_result_is_named() {
    let mut store = Store::new();
    let pins = [0.0, 0.5].map(|extra| build(&mut store, &[], &base(extra)));
    let [one, two] = pins.map(|pin| Graph::open(&store, pin).unwrap());
    let mut s = Session::new(Pupil::default(), &one, LIMITS).unwrap();
    let (mut log, saved) = Log::of(LINEAGE, "s", &Bits, &s).unwrap();
    s.hand_over(saved).unwrap();
    for value in [1.0, 0.75, 0.375] {
        s.observe(&one, [(PROMPT, value), (WAITS, 1.0)]).unwrap();
    }
    s.revise_from(&two, 2, None).unwrap();
    s.observe(&two, [(PROMPT, 0.5)]).unwrap();
    // What is not saved has no digest to stand on.
    let early = s.checkpoint(&two, &Bits).unwrap_err();
    assert_eq!(early, Refusal::Graph(knotrail::Error::Stale));
    let keep = |log: &mut Log, s: &mut Session<Pupil>| {
        let saved = log.add(&Bits, s).unwrap();
        s.hand_over(saved).unwrap();
    };
    keep(&mut log, &mut s);
    let checkpoint = s.checkpoint(&two, &Bits).unwrap();
    keep(&mut log, &mut s);
    log.attach(checkpoint).unwrap();
    let entry = log.entries().len() as u64 - 1;
    let verify = |log: &Log, ops| {
        let receipt = log.verify_session(entry, ops, &Bits, &store, LIMITS, Budget::UNLIMITED);
        receipt.unwrap()
    };
    let honest = verify(&log, Pupil::default());
    assert_eq!(honest.finding, None);
    let drifting = Pupil::default();
    drifting.drift.store(1, Relaxed);
    let finding = verify(&log, drifting).finding;
    assert!(
        matches!(finding, Some(Finding::Result { .. })),
        "{finding:?}"
    );

    s.admit(&honest).unwrap();
    keep(&mut log, &mut s);
    let made = log.session(Pupil::default(), &Bits, &store, LIMITS, Budget::UNLIMITED);
    let mut twin = made.unwrap();
    for s in [&mut twin, &mut s] {
        s.observe(&two, [(PROMPT, 2.0), (WAITS, 0.5)]).unwrap();
        s.intervene(&two, 0, 5, Some(3.0)).unwrap();
        s.revise_from(&one, 1, None).unwrap();
        s.settle(&one).unwrap();
        assert!(s.checkpoints()[0].is_void);
        assert_eq!(s.admit(&honest), Err(Unadmitted::Void));
    }
    for (tick, id) in (0..s.ticks()).flat_map(|tick| (1..9).map(move |id| (tick, id))) {
        if twin.status(tick, id) == Some(Status::Lost) {
            twin.demand(&one, tick, [id]).unwrap();
        }
    }
    assert!(seen(&twin) == seen(&s));
}

/// Ticks before each of three checkpoints.
const EACH: u32 = 4;
fn told(tick: u32) -> [(u64, f64); 2] {
    [(PROMPT, f64::from(tick * 7 % 11) / 4.0), (WAITS, 1.0)]
}
/// Three checkpoints, of which the first two count, the last entry, and every commit by itself.
fn three_marks() -> (Log, Evolution<Pupil>, u64, Vec<Commit>) {
    let mut store = Store::new();
    let mut each = vec![commit(&store, &[], &base(0.0)).unwrap()];
    let first = each[0].clone().admit(&mut store).unwrap();
    let graph = Graph::open(&store, first).unwrap();
    let mut e = Evolution::new(Pupil::new(0), &graph, LIMITS).unwrap();
    let (mut log, saved) = Log::of(LINEAGE, "pupil", &Bits, e.session()).unwrap();
    e.hand_over(saved).unwrap();
    let mut last = 0;
    for part in 0..3 {
        for tick in 0..EACH {
            let evolved = e.observe(&mut store, told(part * EACH + tick)).unwrap();
            each.extend(evolved.commits);
        }
        last = mark(&mut log, &mut e, &store);
        if part < 2 {
            let receipt = verify(&log, last, &mut store, 0);
            assert!(receipt.finding.is_none());
            assert_eq!(e.admit(&receipt), Ok(true));
            save(&mut log, &mut e);
        }
    }
    (log, e, last, each)
}
/// Verify the last checkpoint with a store that lacks some commits. **They are learned again.**
/// Whoever starts behind them without a look confirms graphs that nobody can read.
fn learns_what_is_missing(log: &Log, last: u64, store: &mut Store<'_>, all: &[Pin], at: &str) {
    let is_there = |store: &Store<'_>, pin: &Pin| Graph::open(store, *pin).is_ok();
    assert!(!all.iter().all(|pin| is_there(store, pin)), "{at}");
    let receipt = verify(log, last, store, 0);
    assert!(receipt.finding.is_none(), "{at}");
    let lost: Vec<usize> = (0..all.len())
        .filter(|n| !is_there(store, &all[*n]))
        .collect();
    assert!(
        lost.is_empty(),
        "{at}: {lost:?}, from {} of {last}",
        receipt.from
    );
}
/// A store in memory has no directory that it could ask, and says so.
#[test]
fn verifying_does_not_start_behind_a_commit_that_a_store_lacks() {
    let (log, e, last, each) = three_marks();
    let all = commits(&e);
    assert!(each.len() > 6, "{}", each.len());
    for missing in 1..each.len() {
        let mut store = Store::new();
        for (_, one) in each.iter().enumerate().filter(|(n, _)| *n != missing) {
            one.clone().admit(&mut store).unwrap();
        }
        learns_what_is_missing(&log, last, &mut store, &all, &format!("without {missing}"));
    }
}
/// The same with a repository, from which one segment after another is gone.
#[cfg(feature = "sqlite")]
#[test]
fn verifying_does_not_start_behind_a_commit_that_a_repository_lacks() {
    let (log, e, last, _) = three_marks();
    let all = commits(&e);
    let scratch = scratch::Scratch::new();
    let file = scratch.0.join("graph");
    let mut repo = Repository::create(&file, Durability::System).unwrap();
    let sessions = std::sync::Arc::new(Sessions::of(&mut repo, Bits, 1 << 24).unwrap());
    let mut store = Store::new();
    let first = commit(&store, &[], &base(0.0)).unwrap();
    repo.publish("main", &first, &[]).unwrap();
    let first = first.admit(&mut store).unwrap();
    let graph = Graph::open(&store, first).unwrap();
    let mut same = Evolution::new(Pupil::new(0), &graph, LIMITS).unwrap();
    for tick in 0..3 * EACH {
        same.observe(&mut store, told(tick)).unwrap();
        // So the commits of each tick get a segment.
        sessions
            .save_evolution(&mut repo, "pupil", &mut same)
            .unwrap();
    }
    assert_eq!(commits(&same), all);
    drop((sessions, same, repo));
    let db = rusqlite::Connection::open(&file).unwrap();
    let mut find = db.prepare("SELECT sequence FROM knotrail_segment").unwrap();
    let rows = find.query_map([], |r| r.get(0)).unwrap();
    let segments: Vec<i64> = rows.map(Result::unwrap).collect();
    drop(find);
    drop(db);
    let mut lacked = 0;
    for segment in segments {
        let copy = scratch.0.join(format!("without-{segment}"));
        std::fs::copy(&file, &copy).unwrap();
        let db = rusqlite::Connection::open(&copy).unwrap();
        db.execute("DELETE FROM knotrail_segment WHERE sequence=?1", [segment])
            .unwrap();
        drop(db);
        let Ok(repo) = Repository::open(&copy, Durability::System) else {
            continue;
        };
        let mut store = repo.load(Verify::OnRead).unwrap();
        if Graph::open(&store, all[0]).is_err() {
            continue;
        }
        lacked += 1;
        learns_what_is_missing(&log, last, &mut store, &all, &format!("{segment}"));
    }
    println!("{lacked} segments were taken out");
    assert!(lacked > 3, "{lacked}");
}
/// Says that it is [`Bits`] and reads something else.
struct Shifted;
impl Codec for Shifted {
    type Value = f64;
    fn version(&self) -> Pin {
        Bits.version()
    }
    fn encode(&self, value: &f64) -> Vec<u8> {
        Bits.encode(value)
    }
    fn decode(&self, bytes: &[u8]) -> Option<f64> {
        Bits.decode(bytes).map(|value| value + 1.0)
    }
}
#[test]
fn a_result_that_reads_as_another_value_is_not_taken_over() {
    let mut store = Store::new();
    let first = build(&mut store, &[], &base(0.0));
    let graph = Graph::open(&store, first).unwrap();
    let mut e = Evolution::new(Pupil::default(), &graph, LIMITS).unwrap();
    e.observe(&mut store, [(PROMPT, 1.0)]).unwrap();
    let (mut log, saved) = Log::of(LINEAGE, "pupil", &Bits, e.session()).unwrap();
    e.hand_over(saved).unwrap();
    let entry = mark(&mut log, &mut e, &store);
    let receipt = verify(&log, entry, &mut store, 0);
    e.admit(&receipt).unwrap();
    save(&mut log, &mut e);
    let (ops, budget) = (Pupil::default(), Budget::UNLIMITED);
    let made = log.evolution(ops, &Shifted, &mut store, LIMITS, budget);
    assert_eq!(made.map(|_| ()).unwrap_err(), Unmade::Value { entry });
}
/// An index answers for occurrences that nobody asked about yet, also for those
/// that read an earlier tick, and a checkpoint has to hold what these read.
#[test]
fn a_checkpoint_holds_the_same_with_an_index() {
    let mut store = Store::new();
    let first = build(&mut store, &[], &base(0.0));
    let index = DeclaredIndex::build(&Pupil::default(), &Graph::open(&store, first).unwrap());
    let index = index.unwrap().admit(&mut store).unwrap();
    let graph = Graph::open(&store, first).unwrap();
    let mut all = vec![];
    // On demand nothing has run, so nobody was asked yet who reads an earlier tick.
    let eager = [None, Some(index)].map(|index| (index, Evaluation::Eager));
    for (index, evaluation) in [eager[0], eager[1], (Some(index), Evaluation::OnDemand)] {
        let options = Options {
            index,
            evaluation,
            ..LIMITS
        };
        let mut s = Session::new(Pupil::default(), &graph, options).unwrap();
        assert_eq!(s.is_indexed(), index.is_some());
        for value in [1.0, 0.75, 0.375] {
            s.observe(&graph, [(PROMPT, value), (WAITS, 1.0)]).unwrap();
        }
        let (mut log, saved) = Log::of(LINEAGE, "s", &Bits, &s).unwrap();
        s.hand_over(saved).unwrap();
        let checkpoint = s.checkpoint(&graph, &Bits).unwrap();
        let saved = log.add(&Bits, &s).unwrap();
        s.hand_over(saved).unwrap();
        log.attach(checkpoint.clone()).unwrap();
        let options = Options { index, ..LIMITS };
        let budget = Budget::UNLIMITED;
        let receipt = log.verify_session(4, Pupil::default(), &Bits, &store, options, budget);
        assert_eq!(receipt.unwrap().finding, None);
        all.push(checkpoint);
    }
    // Two ticks back reads one occurrence and one tick back another.
    assert!(all[0].results() > 8);
    assert!(all[0] == all[1] && all[0] == all[2]);
}
/// Restoring what was lost has a limit of its own, for each call. A call that
/// needs more is refused by that name and changes nothing.
#[test]
fn restoring_has_a_limit_of_its_own() {
    let mut store = Store::new();
    let first = build(&mut store, &[], &base(0.0));
    let graph = Graph::open(&store, first).unwrap();
    let mut e = Evolution::new(Pupil::default(), &graph, LIMITS).unwrap();
    for value in [1.0, 0.75, 0.375, 0.5] {
        e.observe(&mut store, [(PROMPT, value), (WAITS, 1.0)])
            .unwrap();
    }
    let (mut log, saved) = Log::of(LINEAGE, "pupil", &Bits, e.session()).unwrap();
    e.hand_over(saved).unwrap();
    let entry = mark(&mut log, &mut e, &store);
    let receipt = verify(&log, entry, &mut store, 0);
    e.admit(&receipt).unwrap();
    save(&mut log, &mut e);
    // Needs what stood at the tick before it, long before the checkpoint.
    let correct = |e: &mut Evolution<Pupil>, store: &mut Store<'_>| {
        e.intervene(store, 1, PROMPT, Some(2.0)).map(|_| ())
    };
    let mut twin = go_on(&log, &mut store, 0);
    correct(&mut twin, &mut store).unwrap();
    let whole = twin.session().spent().restoring.operations;
    correct(&mut e, &mut store).unwrap();
    assert_eq!(twin.session().spent().logical, e.session().spent().logical);
    assert!(whole > 0);
    for most in 0..=whole {
        let mut twin = go_on(&log, &mut store, 0);
        let before = seen(twin.session());
        twin.change_options(|o| o.restoring.operations = most);
        let done = correct(&mut twin, &mut store);
        if most == whole {
            done.unwrap();
            continue;
        }
        let refusal = Refusal::Budget(Measure::Restoring, Resource::Operations);
        assert_eq!(done.unwrap_err(), refusal);
        assert!(seen(twin.session()) == before);
        // What was refused is still lost, and not work of the next call.
        twin.change_options(|o| o.restoring = Work::UNLIMITED);
        correct(&mut twin, &mut store).unwrap();
        let spent = twin.session().spent();
        assert_eq!(spent.logical, e.session().spent().logical);
        assert_eq!(spent.restoring.operations, whole);
    }
}
/// Prints what making and verifying a checkpoint cost. Run with --ignored
/// --nocapture.
#[test]
#[ignore = "a measurement"]
fn what_a_checkpoint_costs() {
    for ticks in [200u64, 2000] {
        let mut store = Store::new();
        let first = build(&mut store, &[], &base(0.0));
        let graph = Graph::open(&store, first).unwrap();
        let mut e = Evolution::new(Pupil::default(), &graph, LIMITS).unwrap();
        for tick in 0..ticks {
            let value = [0.375, 1.0, 0.75, 0.25][tick as usize % 4];
            e.observe(&mut store, [(PROMPT, value), (WAITS, 1.0)])
                .unwrap();
        }
        let (mut log, saved) = Log::of(LINEAGE, "pupil", &Bits, e.session()).unwrap();
        e.hand_over(saved).unwrap();
        let mut from = "the start";
        for more in [0, 100] {
            for tick in 0..more {
                let value = [0.375, 1.0][tick as usize % 2];
                e.observe(&mut store, [(PROMPT, value), (WAITS, 1.0)])
                    .unwrap();
            }
            save(&mut log, &mut e);
            let before = CALLS.load(Relaxed);
            let checkpoint = e.checkpoint(&store, &Bits).unwrap();
            let asked = CALLS.load(Relaxed) - before;
            let made = e.session().spent();
            save(&mut log, &mut e);
            let size = (checkpoint.as_bytes().len(), checkpoint.results());
            log.attach(checkpoint).unwrap();
            let entry = log.entries().len() as u64 - 1;
            let (before, start) = (CALLS.load(Relaxed), std::time::Instant::now());
            let receipt = verify(&log, entry, &mut store, 0);
            assert_eq!(receipt.finding, None);
            let calls = CALLS.load(Relaxed) - before;
            let time = start.elapsed();
            println!("{} ticks, (bytes, results) {size:?}", ticks + more);
            println!("  made with {made:?}, {asked} calls of the consumer");
            println!("  verified from {from} with {calls} calls in {time:?}");
            e.admit(&receipt).unwrap();
            save(&mut log, &mut e);
            from = "100 ticks before";
        }
    }
}
