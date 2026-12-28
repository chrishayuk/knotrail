#![cfg(feature = "compute")]
//! A session whose ticks run on different commits is what plain recursion and a
//! session that got each commit at its tick say. Its log makes it again.
#[path = "learning/history.rs"]
#[allow(dead_code)]
mod history;
mod learning;
mod logged;
#[path = "random/xorshift_high.rs"]
mod random;

use history::mix;
use knotrail::{compute::*, ordered2::*, Pin};
use learning::{base, body, build, wire, LIMITS};
use logged::{seen, Bits, Pupil, Seen, LINEAGE, PROMPT, WAITS};
use random::Random;
use std::collections::{BTreeMap, BTreeSet};

const HISTORIES: u64 = 40;
const CALLS: usize = 40;
const EXTRA: u64 = 9;

/// What was supplied, and the commit of each tick, without the engine.
#[derive(Clone, Default)]
struct Told {
    commits: Vec<Pin>,
    observed: Vec<BTreeMap<u64, f64>>,
    replaced: BTreeMap<(u64, u64), f64>,
    withdrawn: BTreeSet<(u64, u64)>,
}
type Values = BTreeMap<u64, Option<f64>>;
/// One result by plain recursion, or None if it waits.
fn plain(
    told: &Told,
    ops: &Pupil,
    g: &Graph<'_>,
    past: &[Values],
    now: &mut Values,
    id: u64,
) -> Option<f64> {
    if let Some(known) = now.get(&id) {
        return *known;
    }
    let tick = past.len() as u64;
    let row = g.row(id).unwrap();
    // What each use reads. None if that waits.
    let mut reads: Vec<Option<Option<f64>>> = vec![];
    for edge in row.uses() {
        reads.push(match ops.delay(edge) {
            0 => plain(told, ops, g, past, now, edge.target).map(Some),
            delay => {
                let then = tick.checked_sub(delay).map(|at| &past[at as usize]);
                match then.and_then(|then| then.get(&edge.target)) {
                    Some(value) => value.map(Some),
                    None => Some(None),
                }
            }
        });
    }
    let place = (tick, id);
    let observed = told.observed[tick as usize].get(&id);
    let observed = observed.filter(|_| !told.withdrawn.contains(&place));
    let result = match (told.replaced.get(&place), reads.iter().all(Option::is_some)) {
        (Some(value), _) => Some(*value),
        (None, false) => None,
        (None, true) => {
            let inputs: Vec<_> = row
                .uses()
                .iter()
                .zip(&reads)
                .map(|(edge, read)| {
                    let value = read.as_ref().unwrap().as_ref();
                    Input::new(*edge, value.map_or(Read::BeforeStart, Read::Value), None)
                })
                .collect();
            let call = Call::new(g.get(id).unwrap(), &inputs, observed);
            let is_ready = ops.waits(&call).unwrap().is_empty();
            is_ready.then(|| ops.run(call).unwrap())
        }
    };
    now.insert(id, result);
    result
}
fn assert_plain(store: &Store<'_>, s: &Session<Pupil>, told: &Told) {
    let (ops, mut past) = (Pupil::default(), vec![]);
    for (tick, commit) in (0u64..).zip(&told.commits) {
        assert_eq!(s.revision_at(tick), Some(*commit));
        let g = Graph::open(store, *commit).unwrap();
        let mut now = Values::new();
        for node in g.nodes().unwrap() {
            let value = plain(told, &ops, &g, &past, &mut now, node.id);
            let is = s.value(tick, node.id).copied();
            assert_eq!(
                is.map(f64::to_bits),
                value.map(f64::to_bits),
                "{} at {tick}",
                node.id
            );
            assert!(s.status(tick, node.id).is_some());
        }
        past.push(now);
    }
}
/// One that was given each commit when its tick came, and learned nothing late
/// but the corrections.
fn stepwise(store: &Store<'_>, told: &Told, tip: Pin, values: u64) -> Session<Pupil> {
    let open = |pin| Graph::open(store, pin).unwrap();
    let first = told.commits.first().copied().unwrap_or(tip);
    let mut s = Session::new(Pupil::new(values), &open(first), LIMITS).unwrap();
    for (tick, commit) in (0u64..).zip(&told.commits) {
        let g = open(*commit);
        s.revise_from(&g, tick, None).unwrap();
        let observed = &told.observed[tick as usize];
        s.observe(&g, observed.iter().map(|(id, value)| (*id, *value)))
            .unwrap();
    }
    s.revise_from(&open(tip), s.ticks(), None).unwrap();
    for ((tick, id), value) in &told.replaced {
        s.intervene(&open(tip), *tick, *id, Some(*value)).unwrap();
    }
    for (tick, id) in &told.withdrawn {
        s.withdraw(&open(tip), *tick, *id).unwrap();
    }
    s
}
fn commits(store: &mut Store<'_>) -> Vec<Pin> {
    let first = build(store, &[], &base(0.0));
    let longer = [
        Edit::SetRow(6, vec![wire(8, 5, 1.0, 0), wire(11, 1, 0.5, 3)]),
        Edit::PutNode(EXTRA, body("Count", 1.0)),
        Edit::SetRow(EXTRA, vec![wire(12, EXTRA, 1.0, 1), wire(13, 6, 0.25, 0)]),
    ];
    let shorter = [
        Edit::SetRow(7, vec![wire(5, 2, 1.0, 0)]),
        Edit::SetRow(8, vec![]),
        Edit::RemoveNode(8),
    ];
    let other = [
        Edit::PutNode(1, body("Source", 2.0)),
        Edit::SetRow(3, vec![wire(1, 3, 1.0, 2), wire(14, 1, 1.0, 0)]),
    ];
    let mut all = vec![first, build(store, &[], &base(0.25))];
    all.extend([&longer[..], &shorter, &other].map(|edits| build(store, &[first], edits)));
    all
}
fn remake(log: &Log, store: &Store<'_>, values: u64) -> Session<Pupil> {
    let ops = Pupil::new(values);
    let made = log.session(ops, &Bits, store, LIMITS, Budget::UNLIMITED);
    let mut made = made.unwrap();
    let tip = Graph::open(store, made.revision()).unwrap();
    made.settle(&tip).unwrap();
    made
}
#[derive(Debug, Default)]
struct Met {
    refused: usize,
    mixed: usize,
    stopped_early: usize,
    kinds: BTreeMap<u8, usize>,
}
#[test]
fn a_session_on_many_commits_is_what_recursion_says_and_its_log_makes_it_again() {
    let mut met = Met::default();
    for seed in 1..=HISTORIES {
        history_of(seed, &mut met);
    }
    println!("{met:?}");
    assert!(met.refused > 200 && met.mixed > 300, "{met:?}");
    assert!(met.stopped_early > 30 && met.kinds.len() == 5, "{met:?}");
}
fn history_of(seed: u64, met: &mut Met) {
    let mut r = Random(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15));
    let values = mix(seed);
    let mut store = Store::new();
    let all = commits(&mut store);
    let open = |pin| Graph::open(&store, pin).unwrap();
    let mut s = Session::new(Pupil::new(values), &open(all[0]), LIMITS).unwrap();
    let (mut log, saved) = Log::of(LINEAGE, "s", &Bits, &s).unwrap();
    s.hand_over(saved).unwrap();
    let mut told = Told::default();
    let mut stood: Vec<Seen> = vec![seen(&s)];
    for _ in 0..CALLS {
        let (tip, ticks) = (open(s.revision()), s.ticks());
        let (tick, node) = (r.next(ticks + 1), 1 + r.next(9));
        let (value, next) = (r.number(), open(all[r.next(all.len() as u64) as usize]));
        let broken = [0, node][usize::from(r.next(6) == 0)];
        s.operations()
            .toy
            .broken
            .store(broken, std::sync::atomic::Ordering::Relaxed);
        let unsaved = s.unsaved();
        let mut then = told.clone();
        let done = match r.next(20) {
            0..=6 => {
                let mut observed = BTreeMap::from([(PROMPT, value)]);
                if r.next(3) > 0 {
                    observed.insert(WAITS, r.number());
                }
                if r.next(12) == 0 {
                    observed.insert(node, r.number());
                }
                then.commits.push(s.revision());
                then.observed.push(observed.clone());
                s.observe(&tip, observed)
            }
            7 | 8 => {
                then.replaced.insert((tick, node), value);
                s.intervene(&tip, tick, node, Some(value))
            }
            9 => {
                then.replaced.remove(&(tick, node));
                s.intervene(&tip, tick, node, None)
            }
            10 => {
                then.withdrawn.insert((tick, PROMPT));
                s.withdraw(&tip, tick, PROMPT)
            }
            11 => {
                then.withdrawn.remove(&(tick, PROMPT));
                s.reinstate(&tip, tick, PROMPT)
            }
            12 | 13 => {
                then.commits.fill(next.commit());
                s.revise(&next)
            }
            14..=16 => {
                let from = tick + u64::from(r.next(9) == 0);
                then.commits
                    .iter_mut()
                    .skip(from as usize)
                    .for_each(|c| *c = next.commit());
                s.revise_from(&next, from, (value > 1.0).then_some([9; 32]))
            }
            17 => {
                s.probe(|probe| {
                    _ = probe.revise_from(&next, tick);
                    let now = open(probe.revision());
                    _ = probe.observe(&now, [(PROMPT, value)]);
                    _ = probe.revise(&tip);
                    _ = probe.intervene(&tip, tick, node, Some(value));
                });
                Err(Refusal::Stopped)
            }
            18 => {
                _ = s.release(&tip, tick);
                _ = s.trace_provenance(&tip);
                Err(Refusal::Stopped)
            }
            _ => {
                let is_early = s.skip_provenance(&tip).unwrap_or(false);
                met.stopped_early += usize::from(is_early);
                Err(Refusal::Stopped)
            }
        };
        s.operations()
            .toy
            .broken
            .store(0, std::sync::atomic::Ordering::Relaxed);
        assert_eq!(
            s.unsaved(),
            unsaved + usize::from(done.is_ok()),
            "seed {seed}"
        );
        let tip = open(s.revision());
        s.settle(&tip).unwrap();
        // One that stops early keeps no provenance to compare.
        let is_early = !s.traces_provenance();
        match done.is_ok() {
            true => told = then,
            false => met.refused += 1,
        }
        met.mixed += usize::from(told.commits.windows(2).any(|two| two[0] != two[1]));
        assert_plain(&store, &s, &told);
        let cold = seen(&stepwise(&store, &told, s.revision(), values));
        match is_early {
            true => assert!(seen(&s).causes().eq(cold.causes()), "seed {seed}"),
            false => assert!(seen(&s) == cold, "seed {seed}"),
        }
        if done.is_ok() {
            stood.push(cold);
        }
        if r.next(3) > 0 {
            continue;
        }
        let saved = log.add(&Bits, &s).unwrap();
        s.hand_over(saved).unwrap();
        assert_eq!(log.entries().len(), stood.len());
        let number = r.next(stood.len() as u64);
        let then = remake(&log.until(number).unwrap(), &store, values);
        assert!(
            seen(&then) == stood[number as usize],
            "seed {seed} entry {number}"
        );
        if r.next(2) == 0 {
            s = remake(&log, &store, values);
        }
    }
    for entry in log.entries().iter().skip(1) {
        *met.kinds.entry(entry.kind() as u8).or_default() += 1;
    }
}
/// An archive keeps one commit for a session, so it cannot keep this one.
#[cfg(feature = "sqlite")]
#[test]
fn an_archive_refuses_a_session_on_several_commits() {
    let file = std::env::temp_dir().join(format!("knotrail-mixed-{}", std::process::id()));
    _ = std::fs::remove_file(&file);
    let archive = Archive::open(&file, Bits, 1 << 20).unwrap();
    let mut store = Store::new();
    let all = commits(&mut store);
    let open = |pin| Graph::open(&store, pin).unwrap();
    let mut s = Session::new(Pupil::default(), &open(all[0]), LIMITS).unwrap();
    s.observe(&open(all[0]), []).unwrap();
    s.revise_from(&open(all[1]), 1, None).unwrap();
    let refused = archive.save("s", &s).unwrap_err();
    assert!(matches!(
        refused,
        Failure::Graph(knotrail::Error::Unsupported)
    ));
    s.revise_from(&open(all[1]), 0, None).unwrap();
    archive.save("s", &s).unwrap();
    drop(archive);
    std::fs::remove_file(&file).unwrap();
}
#[test]
fn a_revision_that_lacks_what_was_observed_later_is_refused() {
    let mut store = Store::new();
    let all = commits(&mut store);
    let open = |pin| Graph::open(&store, pin).unwrap();
    let mut s = Session::new(Pupil::default(), &open(all[0]), LIMITS).unwrap();
    s.observe(&open(all[0]), [(8, 1.0)]).unwrap();
    s.observe(&open(all[0]), []).unwrap();
    let shorter = open(all[3]);
    assert_eq!(s.revise(&shorter).unwrap_err(), Refusal::Stranded(8));
    assert_eq!(
        s.revise_from(&shorter, 0, None).unwrap_err(),
        Refusal::Stranded(8)
    );
    s.revise_from(&shorter, 1, None).unwrap();
    assert_eq!(
        s.revise_from(&shorter, 0, None).unwrap_err(),
        Refusal::Stranded(8)
    );
    assert_eq!((s.value(0, 8).is_some(), s.value(1, 8)), (true, None));
}
/// Stopping early ends with the first tick on another commit, and nothing that
/// it left out stays missing.
#[test]
fn moving_later_ticks_ends_stopping_early() {
    let mut store = Store::new();
    let all = commits(&mut store);
    let open = |pin| Graph::open(&store, pin).unwrap();
    let mut told = [false, true].map(|skips| {
        let mut s = Session::new(Pupil::default(), &open(all[0]), LIMITS).unwrap();
        for value in [1.0, 2.0, 3.0] {
            s.observe(&open(all[0]), [(PROMPT, value), (WAITS, 1.0)])
                .unwrap();
        }
        assert_eq!(skips, skips && s.skip_provenance(&open(all[0])).unwrap());
        s.intervene(&open(all[0]), 0, PROMPT, Some(4.0)).unwrap();
        assert_eq!(s.traces_provenance(), !skips);
        s
    });
    for s in &mut told {
        s.revise_from(&open(all[4]), 1, None).unwrap();
        assert!(s.traces_provenance());
    }
    let provenance = |s: &Session<Pupil>| -> Vec<_> {
        let places = (0..3).flat_map(|tick| (0..=8).map(move |id| (tick, id)));
        places.map(|(tick, id)| s.provenance(tick, id)).collect()
    };
    assert!(provenance(&told[0]).iter().any(Option::is_some));
    assert_eq!(provenance(&told[0]), provenance(&told[1]));
    assert_eq!(seen(&told[0]), seen(&told[1]));
}
#[test]
fn earlier_ticks_keep_their_commit_and_the_log_says_why() {
    let mut store = Store::new();
    let all = commits(&mut store);
    let open = |pin| Graph::open(&store, pin).unwrap();
    let mut s = Session::new(Pupil::default(), &open(all[0]), LIMITS).unwrap();
    for _ in 0..4 {
        s.observe(&open(all[0]), [(PROMPT, 1.0), (WAITS, 1.0)])
            .unwrap();
    }
    let before: Vec<_> = (0..2).map(|tick| s.cause(tick, 5)).collect();
    let reason = [6; 32];
    let trace = s.revise_from(&open(all[4]), 2, Some(reason)).unwrap();
    assert!(trace.events().all(|(tick, ..)| tick >= 2));
    assert_eq!(
        (0..2).map(|tick| s.cause(tick, 5)).collect::<Vec<_>>(),
        before
    );
    let graphs: Vec<_> = (0..4).map(|tick| s.revision_at(tick).unwrap()).collect();
    assert_eq!(graphs, [all[0], all[0], all[4], all[4]]);
    assert_eq!(s.revision(), all[4]);
    // Far too late for a tick that is not there.
    let late = s.revise_from(&open(all[1]), 5, None);
    assert_eq!(late.unwrap_err(), Refusal::Absent(Absent::Tick(5)));
    // Stopping early needs one commit for all ticks.
    assert!(!s.skip_provenance(&open(all[4])).unwrap());
    let (log, _) = Log::of(LINEAGE, "s", &Bits, &s).unwrap();
    let last = &log.entries()[5];
    let revise = Fact::Revise {
        from: 2,
        reason: Some(reason),
    };
    assert_eq!((last.fact().unwrap(), last.commit()), (revise, all[4]));
    // An evolution finds out for itself what later ticks run on.
    assert_eq!(log.begin().subject, Subject::Session);
    let budget = Budget::UNLIMITED;
    let made = log.evolution(Pupil::default(), &Bits, &mut store, LIMITS, budget);
    let refused = made.unwrap_err();
    assert_eq!(refused.to_string(), "the log is that of a session");
}
