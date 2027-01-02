#![cfg(feature = "compute")]
//! An evolution that is made again from its log is the one that wrote it, at any
//! moment of any history.
#[path = "learning/history.rs"]
#[allow(dead_code)]
mod history;
mod learning;
mod logged;
#[path = "random/xorshift_high.rs"]
mod random;

use history::mix;
use knotrail::{compute::*, ordered2::*, Pin};
use learning::{base, build, LEARNED, LIMITS};
use logged::{seen, Bits, Pupil, Seen, LINEAGE, PROMPT, WAITS};
use random::Random;
use std::{
    panic::{catch_unwind, AssertUnwindSafe},
    sync::{
        atomic::{AtomicU64, Ordering::Relaxed},
        Arc,
    },
};

const HISTORIES: u64 = 60;
const CALLS: usize = 45;

fn remake(log: &Log, store: &mut Store<'_>, values: u64) -> Evolution<Pupil> {
    let ops = Pupil::new(values);
    let made = log.evolution(ops, &Bits, store, LIMITS, Budget::UNLIMITED);
    let mut made = made.unwrap();
    made.settle(store).unwrap();
    made
}
/// What one random history came across.
#[derive(Debug, Default)]
struct Met {
    refused: usize,
    panicked: usize,
    learned: usize,
    pending: usize,
    remade: usize,
    kinds: std::collections::BTreeMap<u8, usize>,
}
/// Do anything at random. Returns whether it was accepted.
fn call(
    e: &mut Evolution<Pupil>,
    store: &mut Store<'_>,
    r: &mut Random,
    bases: &[Pin],
    met: &mut Met,
) -> bool {
    let ticks = e.session().ticks();
    // One tick too many now and then, and occurrences that are not there.
    let tick = r.next(ticks + 1);
    let node = match r.next(4) {
        0 => LEARNED + r.next(9),
        _ => 1 + r.next(8),
    };
    let value = r.number();
    let choice = r.next(20);
    let trouble = r.next(6);
    let calls = r.next(60);
    match trouble {
        0 => e.session().operations().burn_after(Some(calls)),
        1 => e.session().operations().toy.broken.store(node, Relaxed),
        2 => {
            let left = AtomicU64::new(calls);
            let stop = move || {
                let is_over = left.load(Relaxed) == 0;
                left.store(left.load(Relaxed).saturating_sub(1), Relaxed);
                is_over
            };
            e.change_options(|o| o.budget.stop = Some(Arc::new(stop)));
        }
        _ => {}
    }
    let mut observed = vec![(PROMPT, value)];
    if r.next(3) > 0 {
        observed.push((WAITS, r.number()));
    }
    if r.next(9) == 0 {
        observed.push((node, r.number()));
    }
    let base = bases[r.next(bases.len() as u64) as usize];
    let run = AssertUnwindSafe(|| match choice {
        0..=8 => e.observe(store, observed.iter().copied()).is_ok(),
        9..=11 => e.intervene(store, tick, node, Some(value)).is_ok(),
        12 | 13 => e.intervene(store, tick, node, None).is_ok(),
        14 | 15 => e.withdraw(store, tick, PROMPT + r.next(2)).is_ok(),
        16 => e.reinstate(store, tick, PROMPT + r.next(2)).is_ok(),
        17 => e.rebase(store, base).is_ok(),
        18 => {
            e.probe(|probe| {
                _ = probe.intervene(store, tick, node, Some(value));
                _ = probe.observe(store, observed.iter().copied());
                _ = probe.rebase(store, base);
            });
            false
        }
        _ => {
            _ = e.release(store, tick);
            _ = e.demand(store, tick, [node]);
            false
        }
    });
    let outcome = catch_unwind(run);
    met.panicked += usize::from(outcome.is_err());
    let ops = e.session().operations();
    ops.burn_after(None);
    ops.toy.broken.store(0, Relaxed);
    e.change_options(|o| o.budget = Budget::UNLIMITED);
    met.refused += usize::from(matches!(outcome, Ok(false)) && choice < 18);
    outcome.unwrap_or(false)
}
#[test]
fn an_evolution_made_from_its_log_is_the_one_that_wrote_it() {
    std::panic::set_hook(Box::new(|info| {
        let burnt = info.payload().downcast_ref::<&str>();
        if burnt.is_none_or(|text| *text != "burnt") {
            eprintln!("{info}");
        }
    }));
    let mut met = Met::default();
    for seed in 1..=HISTORIES {
        history_of(seed, &mut met);
    }
    println!("{met:?}");
    assert!(met.refused > 200 && met.panicked > 50, "{met:?}");
    assert!(met.learned > 500 && met.pending > 500, "{met:?}");
    assert!(met.remade > 500 && met.kinds.len() == 5, "{met:?}");
}
fn history_of(seed: u64, met: &mut Met) {
    let mut r = Random(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15));
    let values = mix(seed);
    let mut store = Store::new();
    let bases = [0.0, 0.25, 1.5].map(|extra| build(&mut store, &[], &base(extra)));
    let first = Graph::open(&store, bases[0]).unwrap();
    let mut e = Evolution::new(Pupil::new(values), &first, LIMITS).unwrap();
    let (mut log, saved) = Log::of(LINEAGE, "pupil", &Bits, e.session()).unwrap();
    e.hand_over(saved).unwrap();
    // How it stood after each entry.
    let mut stood: Vec<Seen> = vec![seen(e.session())];
    for _ in 0..CALLS {
        let unsaved = e.session().unsaved();
        let is_accepted = call(&mut e, &mut store, &mut r, &bases, met);
        assert_eq!(
            e.session().unsaved(),
            unsaved + usize::from(is_accepted),
            "seed {seed}"
        );
        // A release or a call that computes later leaves nothing to compare.
        e.settle(&store).unwrap();
        let now = seen(e.session());
        match is_accepted {
            true => stood.push(now),
            false => assert!(now == stood[stood.len() - 1], "seed {seed}"),
        }
        if r.next(3) > 0 {
            continue;
        }
        let saved = log.add(&Bits, e.session()).unwrap();
        e.hand_over(saved).unwrap();
        assert_eq!(
            (e.session().unsaved(), log.entries().len()),
            (0, stood.len())
        );
        let number = r.next(stood.len() as u64);
        let mut fresh = store_with(&store, &bases);
        let then = remake(&log.until(number).unwrap(), &mut fresh, values);
        assert!(
            seen(then.session()) == stood[number as usize],
            "seed {seed} entry {number}"
        );
        met.remade += 1;
        if r.next(2) == 0 {
            // Go on with the one that was made again.
            e = remake(&log, &mut store, values);
            assert!(seen(e.session()) == stood[stood.len() - 1], "seed {seed}");
        }
    }
    let last = &stood[stood.len() - 1];
    met.learned += last
        .graphs
        .windows(2)
        .filter(|two| two[0] != two[1])
        .count();
    met.pending += last.pending();
    for entry in log.entries().iter().skip(1) {
        *met.kinds.entry(entry.kind() as u8).or_default() += 1;
    }
    let kept = log
        .entries()
        .iter()
        .map(|e| (e.as_bytes().to_vec(), e.digest()));
    assert_eq!(Log::read(kept).unwrap(), log);
}
/// Which ticks a change reaches is decided, and the others are not visited. One that
/// was reached and not visited would keep an answer that is old and looks right. So
/// this compares with learning every tick again, while results are given up, there is
/// no wait for what is computed later, and the evolution stops and goes on.
#[test]
fn no_tick_that_a_change_reaches_is_left_out() {
    let mut met = Reached::default();
    for seed in 1..=HISTORIES {
        reached_in(seed, &mut met);
    }
    println!("{met:?}");
    assert!(met.moved > 100 && met.kept > 100, "{met:?}");
    assert!(met.pending > 100 && met.restarts > 100, "{met:?}");
}
/// Corrections while something was given up, by whether they moved a later graph.
#[derive(Debug, Default)]
struct Reached {
    moved: usize,
    kept: usize,
    pending: usize,
    restarts: usize,
}
fn reached_in(seed: u64, met: &mut Reached) {
    let mut r = Random(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0xA5A5);
    let values = mix(seed);
    let mut store = Store::new();
    let bases = [0.0, 0.25, 1.5].map(|extra| build(&mut store, &[], &base(extra)));
    let first = Graph::open(&store, bases[0]).unwrap();
    let mut e = Evolution::new(Pupil::new(values), &first, LIMITS).unwrap();
    let (mut log, saved) = Log::of(LINEAGE, "pupil", &Bits, e.session()).unwrap();
    e.hand_over(saved).unwrap();
    let graphs = |e: &Evolution<Pupil>| -> Vec<Pin> {
        let s = e.session();
        let mut all: Vec<Pin> = (0..s.ticks()).filter_map(|t| s.revision_at(t)).collect();
        all.push(s.revision());
        all
    };
    for _ in 0..CALLS {
        e.change_options(|o| {
            o.evaluation = [Evaluation::Eager, Evaluation::OnDemand][r.next(2) as usize];
            o.remembered = [0, 1 << 12][r.next(2) as usize];
        });
        let ticks = e.session().ticks();
        let released = r.next(ticks + 1);
        if r.next(2) == 0 {
            e.release(&store, released).unwrap();
        }
        let before = graphs(&e);
        let is_released = (0..ticks).any(|t| e.session().status(t, PROMPT).is_none());
        let (tick, value) = (r.next(ticks + 1), r.number());
        let choice = r.next(16);
        let base = bases[r.next(3) as usize];
        let is_accepted = match choice {
            0..=5 => {
                let mut observed = vec![(PROMPT, value)];
                observed.extend((r.next(3) > 0).then(|| (WAITS, r.number())));
                e.observe(&mut store, observed).is_ok()
            }
            6..=9 => {
                let node = [1 + r.next(8), LEARNED + r.next(9)][usize::from(r.next(4) == 0)];
                let value = (r.next(3) > 0).then_some(value);
                e.intervene(&mut store, tick, node, value).is_ok()
            }
            10..=12 => e.withdraw(&mut store, tick, PROMPT + r.next(2)).is_ok(),
            13 | 14 => e.reinstate(&mut store, tick, PROMPT + r.next(2)).is_ok(),
            _ => e.rebase(&mut store, base).is_ok(),
        };
        let now = graphs(&e);
        if !is_accepted {
            assert_eq!(now, before, "seed {seed}");
        } else if (6..15).contains(&choice) && is_released {
            match now == before {
                true => met.kept += 1,
                false => met.moved += 1,
            }
        }
        let saved = log.add(&Bits, e.session()).unwrap();
        e.hand_over(saved).unwrap();
        // The same evidence, with every tick learned again.
        let mut whole = remake(&log, &mut store, values);
        whole.release(&store, u64::MAX).unwrap();
        whole.rebase(&mut store, now[0]).unwrap();
        assert_eq!(now, graphs(&whole), "seed {seed}");
        if r.next(4) == 0 {
            whole.settle(&store).unwrap();
            e.settle(&store).unwrap();
            let (is, should) = (seen(e.session()), seen(whole.session()));
            assert!(is == should, "seed {seed}");
            met.pending += is.pending();
        }
        if r.next(6) == 0 {
            // What it had computed is lost with it.
            let made = log.evolution(
                Pupil::new(values),
                &Bits,
                &mut store,
                LIMITS,
                Budget::UNLIMITED,
            );
            e = made.unwrap();
            met.restarts += 1;
        }
    }
}
/// A store that has only the commits to start from.
fn store_with(store: &Store<'_>, bases: &[Pin]) -> Store<'static> {
    let mut fresh = Store::new();
    for base in bases {
        let packed = compact(store, &[*base], 1 << 20).unwrap();
        fresh
            .attach(packed.bytes().to_vec(), packed.pin(), Verify::Now)
            .unwrap();
    }
    fresh
}
fn short(store: &mut Store<'_>) -> (Evolution<Pupil>, Log) {
    let first = build(store, &[], &base(0.0));
    let graph = Graph::open(store, first).unwrap();
    let mut e = Evolution::new(Pupil::default(), &graph, LIMITS).unwrap();
    for value in [0.375, 1.0, 0.75, 0.125, 0.5] {
        e.observe(store, [(PROMPT, value), (WAITS, 1.0)]).unwrap();
    }
    e.intervene(store, 1, PROMPT, Some(2.0)).unwrap();
    let (log, _) = Log::of(LINEAGE, "pupil", &Bits, e.session()).unwrap();
    (e, log)
}
#[test]
fn a_learner_that_is_not_deterministic_is_refused_with_both_commits() {
    let mut store = Store::new();
    let (e, log) = short(&mut store);
    let ops = Pupil::default();
    ops.drift.store(1, Relaxed);
    let made = log.evolution(ops, &Bits, &mut store, LIMITS, Budget::UNLIMITED);
    match made.unwrap_err() {
        Unmade::OtherCommit {
            entry,
            logged,
            made,
            ..
        } => {
            assert_eq!(logged, log.entries()[entry as usize].commit());
            assert_ne!(logged, made);
            assert!(entry <= e.session().ticks());
        }
        other => panic!("{other}"),
    }
}
/// Reads the same bytes and says that it does not.
struct Other;
impl Codec for Other {
    type Value = f64;
    fn version(&self) -> Pin {
        [9; 32]
    }
    fn encode(&self, value: &f64) -> Vec<u8> {
        Bits.encode(value)
    }
    fn decode(&self, bytes: &[u8]) -> Option<f64> {
        Bits.decode(bytes)
    }
}
#[test]
fn another_contract_is_refused_by_name() {
    let mut store = Store::new();
    let (mut e, mut log) = short(&mut store);
    let budget = Budget::UNLIMITED;
    let new = Pupil {
        version: [8; 32],
        ..Pupil::default()
    };
    let numerics = Pupil {
        numerics: None,
        ..Pupil::default()
    };
    for (ops, part) in [(new, " operations"), (numerics, " numerics")] {
        let made = log.evolution(ops, &Bits, &mut store, LIMITS, budget.clone());
        let message = made.unwrap_err().to_string();
        assert!(message.ends_with(part), "{message}");
    }
    let made = log.evolution(Pupil::default(), &Other, &mut store, LIMITS, budget);
    let message = made.unwrap_err().to_string();
    assert!(message.ends_with(" codec"), "{message}");
    // Nor is an evolution a session.
    let budget = Budget::UNLIMITED;
    let made = log.session(Pupil::default(), &Bits, &store, LIMITS, budget);
    let logged = Subject::Evolution;
    assert_eq!(log.begin().subject, logged);
    assert_eq!(made.unwrap_err(), Unmade::Subject { logged });
    // Nor does another codec go on with it.
    let (_, saved) = Log::of(LINEAGE, "pupil", &Bits, e.session()).unwrap();
    e.hand_over(saved).unwrap();
    let added = log.add(&Other, e.session());
    assert_eq!(added.unwrap_err(), knotrail::Error::Unsupported);
    let _ = log.add(&Bits, e.session()).unwrap();
}
/// The beginning keeps the limit that it was made under, whatever budget makes
/// it again.
#[test]
fn it_can_be_saved_again_whatever_limit_it_began_and_was_made_again_under() {
    let limited = |operations| {
        let mut budget = Budget::UNLIMITED;
        budget.logical.operations = operations;
        budget
    };
    let none = Budget::UNLIMITED;
    for (began, again) in [
        (limited(10_000), none.clone()),
        (none.clone(), limited(1_000_000)),
        (limited(10_000), limited(1_000_000)),
        (none.clone(), none),
    ] {
        let mut store = Store::new();
        let first = build(&mut store, &[], &base(0.0));
        let graph = Graph::open(&store, first).unwrap();
        let options = Options {
            budget: began.clone(),
            ..LIMITS
        };
        let mut e = Evolution::new(Pupil::default(), &graph, options).unwrap();
        e.observe(&mut store, [(PROMPT, 1.0)]).unwrap();
        let (mut log, _) = Log::of(LINEAGE, "pupil", &Bits, e.session()).unwrap();
        let bounded = Some(began.logical).filter(|limit| *limit != Work::UNLIMITED);
        assert_eq!(log.entries()[0].limit(), bounded);
        let made = log.evolution(Pupil::default(), &Bits, &mut store, LIMITS, again);
        let mut made = made.unwrap();
        made.observe(&mut store, [(PROMPT, 2.0)]).unwrap();
        let saved = log.add(&Bits, made.session()).unwrap();
        assert_eq!(saved.entries(), 3);
    }
}
#[test]
fn making_it_again_has_one_budget_of_its_own() {
    let mut store = Store::new();
    let (e, log) = short(&mut store);
    let mut make = |operations| {
        let physical = Work {
            operations,
            ..Work::UNLIMITED
        };
        let budget = Budget {
            physical,
            ..Budget::UNLIMITED
        };
        log.evolution(Pupil::default(), &Bits, &mut store, LIMITS, budget)
    };
    let spent = make(u64::MAX)
        .unwrap()
        .session()
        .spent()
        .physical
        .operations;
    // Each tick has two editors and what they read.
    assert!(spent > e.session().ticks() * 2, "{spent}");
    assert!(make(spent).is_ok());
    let refused = make(spent - 1).unwrap_err();
    assert!(
        matches!(
            refused,
            Unmade::Refused {
                refusal: Refusal::Budget(..),
                ..
            }
        ),
        "{refused}"
    );
}
#[test]
fn a_log_from_a_probe_or_out_of_order_is_refused() {
    let mut store = Store::new();
    let (mut e, mut log) = short(&mut store);
    let (_, saved) = Log::of(LINEAGE, "pupil", &Bits, e.session()).unwrap();
    e.probe(|probe| {
        let of = Log::of(LINEAGE, "pupil", &Bits, probe.session());
        assert_eq!(of.unwrap_err(), knotrail::Error::Unsupported);
    });
    // This one was never handed over.
    assert_eq!(
        log.add(&Bits, e.session()).unwrap_err(),
        knotrail::Error::Stale
    );
    // What came after the save stays.
    e.observe(&mut store, [(PROMPT, 0.25)]).unwrap();
    e.hand_over(saved.clone()).unwrap();
    assert_eq!(e.session().unsaved(), 1);
    assert_eq!(e.hand_over(saved).unwrap_err(), knotrail::Error::Stale);
    let saved = log.add(&Bits, e.session()).unwrap();
    let (mut other, _) = short(&mut store);
    assert_eq!(
        other.hand_over(saved.clone()).unwrap_err(),
        knotrail::Error::Stale
    );
    e.hand_over(saved).unwrap();
    assert!(Log::of(LINEAGE, "pupil", &Bits, e.session()).is_err());
    // What was made from a part of the log cannot go on where the log ends.
    let part = log.until(3).unwrap();
    let old = remake(&part, &mut store, 0);
    assert_eq!(
        log.add(&Bits, old.session()).unwrap_err(),
        knotrail::Error::Stale
    );
}
