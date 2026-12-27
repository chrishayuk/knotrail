#![cfg(all(feature = "compute", feature = "sqlite"))]
//! Trying changes to a learned history and taking all of them back.
#[path = "learning/history.rs"]
mod history;
mod learning;
#[path = "random/xorshift.rs"]
mod random;

use history::{cold, mix, start, History, Refused, NOBODY, NODES};
use knotrail::{compute::*, ordered2::*, Pin};
use learning::{base, build, Toy, LEARNED, LIMITS};
use random::Random;
use std::{collections::BTreeMap, path::Path, sync::atomic::Ordering};

/// The bits of a value, its cause and its provenance.
type Known = (Option<u64>, Option<Pin>, Option<Pin>);
/// Everything that can be seen of an evolution, by tick and occurrence.
#[derive(Debug, PartialEq)]
struct Seen {
    ticks: u64,
    graphs: Vec<Option<Pin>>,
    /// What the last tick learned.
    tip: Pin,
    results: BTreeMap<(u64, u64), Known>,
}
fn seen(session: &Session<Toy>) -> Seen {
    let ticks = session.ticks();
    let places = (0..ticks).flat_map(|tick| (0..=2 * LEARNED + NODES).map(move |id| (tick, id)));
    let result = |(tick, id)| {
        let value = session.value(tick, id).map(|v| v.to_bits());
        let how = (session.cause(tick, id), session.provenance(tick, id));
        ((tick, id), (value, how.0, how.1))
    };
    Seen {
        ticks,
        graphs: (0..ticks).map(|tick| session.revision_at(tick)).collect(),
        tip: session.revision(),
        results: places.map(result).collect(),
    }
}
/// One change to a history, applied to an evolution in or out of a probe.
#[derive(Clone, Copy, Debug)]
enum Change {
    Replace(u64, u64, Option<f64>),
    Observe(u64, f64),
}
impl Change {
    fn random(r: &mut Random, ticks: u64) -> Self {
        match r.next(3) {
            0 => Self::Observe(1 + r.next(2), r.number()),
            _ => {
                let value = (r.next(4) > 0).then(|| r.number());
                Self::Replace(r.next(ticks), 1 + r.next(NODES), value)
            }
        }
    }
    fn note(self, history: &mut History) {
        match self {
            Self::Replace(tick, id, Some(v)) => _ = history.replaced.insert((tick, id), v),
            Self::Replace(tick, id, None) => _ = history.replaced.remove(&(tick, id)),
            Self::Observe(id, v) => history.observations.push(vec![(id, v)]),
        }
    }
    fn apply(self, e: &mut Evolution<Toy>, store: &mut Store<'_>) -> Result<Evolved, Refused> {
        match self {
            Self::Replace(tick, id, v) => e.intervene(store, tick, id, v),
            Self::Observe(id, v) => e.observe(store, [(id, v)]),
        }
    }
    fn attempt(
        self,
        e: &mut EvolutionProbe<'_, Toy>,
        store: &mut Store<'_>,
    ) -> Result<Evolved, Refused> {
        match self {
            Self::Replace(tick, id, v) => e.intervene(store, tick, id, v),
            Self::Observe(id, v) => e.observe(store, [(id, v)]),
        }
    }
}
fn break_at(session: &Session<Toy>, node: u64) {
    session.operations().broken.store(node, Ordering::Relaxed);
}
#[test]
fn a_probe_learns_what_a_cold_run_would_and_leaves_nothing_behind() {
    let (mut refused, mut changed, mut redirected) = (0, 0, 0);
    for seed in 1..=60 {
        let r = &mut Random(seed * 104_729);
        let mut store = Store::new();
        let first = build(&mut store, &[], &base(0.0));
        let mut history = History::default();
        let g = Graph::open(&store, first).unwrap();
        let mut e = Evolution::new(Toy::new(mix(seed)), &g, LIMITS).unwrap();
        for _ in 0..3 {
            let change = Change::Observe(1 + r.next(2), r.number());
            change.apply(&mut e, &mut store).unwrap();
            change.note(&mut history);
        }
        for _ in 0..6 {
            let before = seen(e.session());
            let mut imagined = history.clone();
            let mut done = vec![];
            e.probe(|probe| {
                for _ in 0..=r.next(3) {
                    let change = Change::random(r, probe.session().ticks());
                    let here = seen(probe.session());
                    break_at(
                        probe.session(),
                        [NOBODY, 1 + r.next(NODES)][r.next(2) as usize],
                    );
                    let outcome = change.attempt(probe, &mut store);
                    break_at(probe.session(), NOBODY);
                    if outcome.is_err() {
                        assert_eq!(seen(probe.session()), here);
                        refused += 1;
                        continue;
                    }
                    change.note(&mut imagined);
                    done.push(change);
                }
                let after = seen(probe.session());
                let other = cold(&store, first, &imagined, mix(seed)).unwrap();
                assert_eq!(after, seen(other.session()));
                redirected += usize::from(before.graphs[..] != after.graphs[..before.graphs.len()]);
                // Whatever has another value is listed, and nothing else.
                let value =
                    |seen: &Seen, place: &(u64, u64)| seen.results.get(place).and_then(|r| r.0);
                let differs = |place: &&(u64, u64)| value(&before, place) != value(&after, place);
                let old = |place: &&(u64, u64)| place.0 < before.ticks;
                let expected: Vec<_> = after.results.keys().filter(old).filter(differs).collect();
                let effects = probe.effects();
                let places: Vec<_> = effects.iter().map(|e| (e.tick, e.node)).collect();
                let listed: Vec<_> = places.iter().filter(old).collect();
                assert_eq!(listed, expected);
                assert!(places
                    .iter()
                    .all(|place| value(&after, place).is_some() || old(&place)));
                changed += places.len();
            });
            assert_eq!(seen(e.session()), before);
            // Go on from here, sometimes with what was just tried.
            if done.is_empty() || r.next(2) == 0 {
                done = vec![Change::random(r, before.ticks)];
            }
            for change in done {
                change.apply(&mut e, &mut store).unwrap();
                change.note(&mut history);
            }
            let other = cold(&store, first, &history, mix(seed)).unwrap();
            assert_eq!(seen(e.session()), seen(other.session()));
        }
    }
    assert!(
        refused > 50 && changed > 1000 && redirected > 50,
        "{refused} {changed} {redirected}"
    );
}
#[test]
fn a_probe_that_panics_leaves_nothing_behind() {
    let mut store = Store::new();
    let (_, mut e) = start(&mut store);
    e.observe(&mut store, [(1, 1.0)]).unwrap();
    let before = seen(e.session());
    let run = || {
        e.probe(|probe| {
            probe.observe(&mut store, [(1, 2.0)]).unwrap();
            probe.intervene(&mut store, 0, 1, Some(0.5)).unwrap();
            panic!("the caller's own");
        })
    };
    let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(run));
    assert!(outcome.is_err());
    assert_eq!(seen(e.session()), before);
}
struct Bits;
impl Codec for Bits {
    type Value = f64;
    fn version(&self) -> Pin {
        knotrail::pin(b"binary64, little endian")
    }
    fn encode(&self, value: &f64) -> Vec<u8> {
        value.to_bits().to_le_bytes().to_vec()
    }
    fn decode(&self, bytes: &[u8]) -> Option<f64> {
        Some(f64::from_bits(u64::from_le_bytes(bytes.try_into().ok()?)))
    }
}
/// It would be there after the probe, and after the process.
#[test]
fn a_probe_cannot_be_saved() {
    const NAME: &str = "main";
    let archive = Archive::open(Path::new(":memory:"), Bits, 1 << 20).unwrap();
    let mut store = Store::new();
    let (first, mut e) = start(&mut store);
    let mut s = Session::new(Toy::default(), &Graph::open(&store, first).unwrap(), LIMITS).unwrap();
    let refused = |saved: Result<(), Failure>| {
        assert!(matches!(
            saved,
            Err(Failure::Graph(knotrail::Error::Unsupported))
        ));
    };
    e.probe(|probe| {
        refused(archive.save_evolution(NAME, probe));
        probe.observe(&mut store, [(1, 2.0)]).unwrap();
        refused(archive.save_evolution(NAME, probe));
    });
    s.probe(|probe| refused(archive.save(NAME, probe)));
    assert_eq!(archive.written(), Written::default());
    archive.save_evolution(NAME, &e).unwrap();
    archive.save(NAME, &s).unwrap();
}
