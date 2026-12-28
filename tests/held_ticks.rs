#![cfg(feature = "compute")]
//! A limit on the ticks that keep their results changes the work and nothing else.
//! One evolution has a limit that changes all the time and its twin has none. Each
//! call ends the same for both, is charged the same and leaves the same log.
//!
//! Both release results by hand as well. To restore something that was dropped can take
//! something that was released. The call pays for that only if it needs it itself.
#[path = "learning/history.rs"]
#[allow(dead_code)]
mod history;
mod learning;
#[allow(dead_code)]
mod logged;
#[path = "random/xorshift_high.rs"]
mod random;

use history::mix;
use knotrail::{compute::*, ordered2::*, Pin};
use learning::{base, build, LEARNED, LIMITS};
use logged::{seen, Bits, Pupil, LINEAGE, PROMPT, WAITS};
use random::Random;

const HISTORIES: u64 = 80;
const CALLS: usize = 45;

#[derive(Debug, Default)]
struct Met {
    accepted: usize,
    refused: usize,
    over_budget: usize,
    restored: usize,
    released: usize,
    dropped: usize,
}
#[test]
fn a_limit_changes_no_answer_and_no_charge() {
    let mut met = Met::default();
    for seed in 1..=HISTORIES {
        history_of(seed, &mut met);
    }
    println!("{met:?}");
    assert!(met.accepted > 1000 && met.refused > 100, "{met:?}");
    assert!(met.over_budget > 50, "{met:?}");
    assert!(
        met.restored > 200 && met.dropped > 1000 && met.released > 300,
        "{met:?}"
    );
}
/// One that holds the results of so many ticks, after some.
fn limited(store: &mut Store<'_>, held: u64, ticks: u64) -> Evolution<Pupil> {
    let first = build(store, &[], &base(0.25));
    let first = Graph::open(store, first).unwrap();
    let options = Options {
        held_ticks: held,
        ..LIMITS
    };
    let mut e = Evolution::new(Pupil::new(7), &first, options).unwrap();
    for tick in 0..ticks {
        let values = [(PROMPT, tick as f64), (WAITS, 1.0)];
        e.observe(store, values).unwrap();
    }
    e
}
#[test]
fn a_refused_tick_drops_nothing() {
    for held in [0, 1, 5, 12] {
        let mut store = Store::new();
        let mut e = limited(&mut store, held, 30);
        let before = seen(e.session());
        e.change_options(|o| o.budget.logical.operations = 1);
        for _ in 0..3 {
            let refused = e.observe(&mut store, [(PROMPT, 1.0)]).unwrap_err();
            assert!(matches!(refused, Refusal::Budget(Measure::Logical, _)));
            assert!(seen(e.session()) == before, "{held} ticks");
        }
    }
}
fn history_of(seed: u64, met: &mut Met) {
    let mut r = Random(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0x5A);
    let values = mix(seed);
    let mut store = Store::new();
    let bases = [0.0, 0.25, 1.5].map(|extra| build(&mut store, &[], &base(extra)));
    let first = Graph::open(&store, bases[0]).unwrap();
    let mut pair = [(); 2].map(|_| Evolution::new(Pupil::new(values), &first, LIMITS).unwrap());
    let mut logs = [0, 1].map(|n: usize| {
        let (log, saved) = Log::of(LINEAGE, "pupil", &Bits, pair[n].session()).unwrap();
        pair[n].hand_over(saved).unwrap();
        log
    });
    for call in 0..CALLS {
        let at = || format!("seed {seed} call {call}");
        let held = r.next(4);
        pair[0].change_options(|o| o.held_ticks = held);
        // Something can be in doubt for another reason than the limit.
        let evaluation = [Evaluation::Eager, Evaluation::OnDemand][r.next(2) as usize];
        for e in &mut pair {
            e.change_options(|o| o.evaluation = evaluation);
        }
        let schedule = [Schedule::Waves, Schedule::OneByOne][r.next(2) as usize];
        for e in &mut pair {
            e.change_options(|o| o.schedule = schedule);
        }
        if r.next(6) == 0 {
            let before = r.next(pair[0].session().ticks() + 1);
            for e in &mut pair {
                e.release(&store, before).unwrap();
            }
            met.released += 1;
        }
        let most = if r.next(5) == 0 { r.next(40) } else { u64::MAX };
        let ticks = pair[0].session().ticks();
        let (choice, tick, value) = (r.next(17), r.next(ticks + 1), r.number());
        let node = [1 + r.next(8), LEARNED + r.next(9)][usize::from(r.next(4) == 0)];
        let waits = (r.next(3) > 0).then(|| (WAITS, r.number()));
        let to = bases[r.next(3) as usize];
        let ends = pair.each_mut().map(|e| {
            e.change_options(|o| o.budget.logical.operations = most);
            let judged = PROMPT + node % 2;
            let done = match choice {
                0..=6 => e.observe(&mut store, [(PROMPT, value)].into_iter().chain(waits)),
                7..=9 => e.intervene(&mut store, tick, node, Some(value)),
                10 | 11 => e.intervene(&mut store, tick, node, None),
                12 | 13 => e.withdraw(&mut store, tick, judged),
                14 => e.reinstate(&mut store, tick, judged),
                15 => e.rebase(&mut store, to),
                _ => e.probe(|probe| {
                    _ = probe.intervene(&mut store, tick, node, Some(value));
                    probe.observe(&mut store, [(PROMPT, value)])
                }),
            };
            let spent = e.session().spent();
            e.change_options(|o| o.budget = Budget::UNLIMITED);
            let commits =
                |evolved: Evolved| Vec::from_iter(evolved.commits.iter().map(Commit::pin));
            (format!("{:?}", done.map(commits)), spent)
        });
        let [(one, spent), (other, spent_there)] = ends;
        assert_eq!(one, other, "{}", at());
        // One that is refused can have come further before it met what it lacked.
        match one.contains("Budget") {
            true => met.over_budget += 1,
            false => assert_eq!(spent.logical, spent_there.logical, "{}", at()),
        }
        assert_eq!(spent_there.restoring.operations, 0);
        met.restored += usize::from(spent.restoring.operations > 0);
        match one.starts_with("Ok") {
            true => met.accepted += 1,
            false => met.refused += 1,
        }
        let ticks = pair[0].session().ticks();
        // No use reads back further than this. What is still there before it is held
        // for that tick too.
        let session = pair[0].session();
        let kept_from = ticks.saturating_sub(9);
        for tick in 0..kept_from {
            for id in 0..=2 * LEARNED + 9 {
                let cause = session.cause(tick, id);
                match cause {
                    None => met.dropped += 1,
                    Some(_) => assert!(
                        (tick..=kept_from).all(|later| {
                            // It can be in doubt there without having ended.
                            let then = session.cause(later, id);
                            then.is_none() || then == cause
                        }),
                        "{} tick {tick} node {id}",
                        at()
                    ),
                }
            }
        }
        let graphs = |e: &Evolution<Pupil>| {
            let s = e.session();
            let all = (0..ticks)
                .map(|t| s.revision_at(t))
                .collect::<Vec<Option<Pin>>>();
            (all, s.revision())
        };
        assert_eq!(graphs(&pair[0]), graphs(&pair[1]), "{}", at());
        for (log, e) in logs.iter_mut().zip(&mut pair) {
            let saved = log.add(&Bits, e.session()).unwrap();
            e.hand_over(saved).unwrap();
        }
        assert!(logs[0] == logs[1], "{}", at());
        // What is held is right, and so is everything once it is asked for.
        let [limited, whole] = &mut pair;
        if r.next(5) == 0 {
            whole.settle(&store).unwrap();
            let should = seen(whole.session());
            seen(limited.session()).assert_part_of(&should, &at);
            limited.change_options(|o| o.held_ticks = u64::MAX);
            limited.settle(&store).unwrap();
            assert!(seen(limited.session()) == should, "{}", at());
        }
    }
}
