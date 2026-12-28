#![cfg(all(feature = "compute", feature = "sqlite"))]
//! Every warm result must equal a cold run of the same graph and history.
#[path = "random/xorshift.rs"]
mod random;
#[path = "saved/shelf.rs"]
mod shelf;
mod signals;

use knotrail::{compute::*, ordered2::*};
use random::Random;
use shelf::Shelf;
use signals::{
    assert_same, audit, build, cell, circuit, cold, edit, node, offer, out, ran, wire, Cell,
    History, Signals, GATE, LATCH, LIMITS, NEVER, SOURCE, SUM,
};
use std::{
    collections::BTreeMap,
    env, fs,
    path::PathBuf,
    process,
    sync::atomic::{AtomicU64, Ordering},
};

/// The meaning of a result, by plain recursion without the engine.
struct Naive<'g> {
    g: Graph<'g>,
    /// Computed with every use depending on history, so its causes say
    /// everything there is to say about where a value came from.
    strict: &'g Session<Signals>,
    ops: Signals,
    history: &'g History,
    known: BTreeMap<(u64, u64), Cell>,
}
impl Naive<'_> {
    fn value(&mut self, tick: u64, id: u64) -> Cell {
        if let Some(v) = self.history.replaced.get(&(tick, id)) {
            return cell(*v);
        }
        if let Some(v) = self.known.get(&(tick, id)) {
            return *v;
        }
        let row = self.g.row(id).unwrap();
        let mut values = vec![None; row.uses().len()];
        self.read(tick, row.uses(), &mut values, |ops, e| !ops.is_candidate(e));
        let given = self.history.observations[tick as usize].iter();
        // A later value for the same occurrence wins.
        let observed = given
            .rev()
            .find(|(node, _)| *node == id)
            .map(|(_, v)| cell(*v));
        let node = self.g.get(id).unwrap();
        let known = self.inputs(tick, row.uses(), &values);
        let call = Call::new(node, &known, observed.as_ref());
        let chosen = self.ops.select(&call).unwrap();
        self.read(tick, row.uses(), &mut values, |_, e| chosen.contains(&e.id));
        let known = self.inputs(tick, row.uses(), &values);
        let call = Call::new(node, &known, observed.as_ref());
        let value = self.ops.run(call).unwrap();
        self.known.insert((tick, id), value);
        value
    }
    fn read(
        &mut self,
        tick: u64,
        uses: &[Outgoing<'_>],
        values: &mut [Option<Cell>],
        wanted: impl Fn(&Signals, &Outgoing<'_>) -> bool,
    ) {
        for (edge, value) in uses.iter().zip(values) {
            if wanted(&self.ops, edge) {
                let at = tick.checked_sub(self.ops.delay(edge));
                *value = at.map(|at| self.value(at, edge.target));
            }
        }
    }
    fn is_told(&self, edge: &Outgoing<'_>) -> bool {
        let target = self.g.get(edge.target).unwrap();
        self.ops.dependence(edge, &target) == Dependence::History
    }
    fn inputs<'c>(
        &self,
        tick: u64,
        uses: &[Outgoing<'c>],
        values: &'c [Option<Cell>],
    ) -> Vec<Input<'c, Cell>> {
        let pair = uses.iter().zip(values);
        pair.map(|(edge, value)| {
            let read = value.as_ref().map_or(Read::Blocked, Read::Value);
            let history = value.filter(|_| self.is_told(edge)).and_then(|_| {
                let at = tick - self.ops.delay(edge);
                self.strict.cause(at, edge.target)
            });
            Input::new(*edge, read, history)
        })
        .collect()
    }
}
fn assert_true(g: &Graph<'_>, s: &Session<Signals>, strict: &Session<Signals>, history: &History) {
    let mut naive = Naive {
        g: *g,
        strict,
        ops: Signals::default(),
        history,
        known: BTreeMap::new(),
    };
    for n in g.nodes().unwrap() {
        for tick in 0..s.ticks() {
            let (a, b) = (naive.value(tick, n.id), s.value(tick, n.id).unwrap());
            let bits = |c: &Cell| (c.out.to_bits(), c.state.to_bits());
            assert_eq!(bits(&a), bits(b), "node {} tick {tick}", n.id);
        }
    }
}
impl Random {
    fn next(&mut self, n: u64) -> u64 {
        self.draw() % n
    }
    fn number(&mut self) -> f64 {
        [0.1, 0.2, 0.3, -0.7, 1e16, -1e16, -0.0][self.next(7) as usize]
    }
}

#[test]
fn a_tick_has_a_revision_only_once_it_ran() {
    let mut store = Store::new();
    let tip = build(&mut store, &[node(1, SOURCE, 0.0)]);
    let g = Graph::open(&store, tip).unwrap();
    let mut s = Session::new(Signals::default(), &g, LIMITS).unwrap();
    assert_eq!(s.revision_at(0), None);
    for ticks in 1..=3 {
        s.observe(&g, []).unwrap();
        assert_eq!(s.revision_at(ticks - 1), Some(tip));
        assert_eq!(s.revision_at(ticks), None);
    }
}
#[test]
fn long_random_histories_match_cold_runs_after_every_step() {
    (1..=16).for_each(random_history);
}
#[test]
#[ignore = "slow"]
fn many_more_long_random_histories() {
    (100..500).for_each(random_history);
}
/// Which uses depend on a value alone. Every fourth history has none and every
/// fourth only such uses. The others mix them.
fn mix(seed: u64) -> u64 {
    match seed % 4 {
        0 => 0,
        1 => u64::MAX,
        _ => seed.wrapping_mul(0x9E37_79B9_7F4A_7C15),
    }
}
fn random_history(seed: u64) {
    const NODES: u64 = 24;
    {
        let mut r = Random(seed * 7919);
        let mut store = Store::new();
        let mut last_edge = 0;
        let mut row = |r: &mut Random, id: u64| {
            let uses = (0..r.next(4)).map(|_| {
                last_edge += 1;
                // Undelayed uses point down, so they cannot form a cycle.
                let make = [wire, wire, offer, audit][r.next(4) as usize];
                match r.next(3) == 0 || id == 1 {
                    true => make(last_edge, 1 + r.next(NODES), r.number(), 1 + r.next(2)),
                    false => make(last_edge, 1 + r.next(id - 1), r.number(), 0),
                }
            });
            Edit::SetRow(id, uses.collect())
        };
        let kind = |r: &mut Random| [SOURCE, SUM, SUM, LATCH, GATE][r.next(5) as usize];
        let mut edits = vec![];
        for id in 1..=NODES {
            edits.push(node(id, kind(&mut r), r.number()));
            edits.push(row(&mut r, id));
        }
        let mut tip = build(&mut store, &edits);
        let first = tip;
        let g = Graph::open(&store, tip).unwrap();
        let mut warm = Session::new(Signals::new(mix(seed)), &g, LIMITS).unwrap();
        let mut history = History {
            observations: vec![],
            replaced: BTreeMap::new(),
        };
        let place = Place::new();
        for step in 0..40 {
            let remembered = [0, 100, 1 << 16][step / 14];
            warm.change_options(|o| {
                o.workers = 1 + step % 3;
                o.remembered = remembered;
            });
            warm.change_options(|o| {
                o.evaluation = match r.next(2) {
                    0 => Evaluation::Eager,
                    _ => Evaluation::OnDemand,
                }
            });
            if r.next(8) == 0 {
                let g = Graph::open(&store, tip).unwrap();
                warm.release(&g, r.next(warm.ticks() + 1)).unwrap();
            }
            if r.next(6) == 0 {
                warm = through_a_file(
                    &mut warm,
                    &store,
                    [0, 200, 1 << 20][r.next(3) as usize],
                    &place,
                );
            }
            let before = tip;
            let choice = r.next(6);
            if choice < 3 {
                let id = 1 + r.next(NODES);
                let change = match choice {
                    0 => node(id, kind(&mut r), r.number()),
                    _ => row(&mut r, id),
                };
                tip = edit(&mut store, tip, &[change]);
            } else if choice == 3 && step % 2 == 0 {
                tip = first;
            }
            let g = Graph::open(&store, tip).unwrap();
            // A broken operation must leave no trace of the attempt.
            let broken = 1 + r.next(NODES);
            warm.operations().broken.store(broken, Ordering::Relaxed);
            if tip != before {
                if warm.revise(&g).is_err() {
                    assert_eq!(warm.revision(), before);
                    warm.operations().broken.store(NEVER, Ordering::Relaxed);
                    warm.revise(&g).unwrap();
                }
            } else if choice == 4 && warm.ticks() > 0 {
                let at = (r.next(warm.ticks()), 1 + r.next(NODES));
                let value = (r.next(3) > 0).then(|| r.number());
                let attempt = warm.intervene(&g, at.0, at.1, value.map(cell));
                if attempt.is_err() {
                    warm.operations().broken.store(NEVER, Ordering::Relaxed);
                    warm.intervene(&g, at.0, at.1, value.map(cell)).unwrap();
                }
                match value {
                    Some(v) => _ = history.replaced.insert(at, v),
                    None => _ = history.replaced.remove(&at),
                }
            } else {
                let values: Vec<_> = (0..r.next(4))
                    .map(|_| (1 + r.next(NODES), r.number()))
                    .collect();
                let cells = || values.iter().map(|(id, v)| (*id, cell(*v)));
                if warm.observe(&g, cells()).is_err() {
                    warm.operations().broken.store(NEVER, Ordering::Relaxed);
                    warm.observe(&g, cells()).unwrap();
                }
                history.observations.push(values);
            }
            assert!(warm.remembered() <= remembered);
            let strict = cold(&store, tip, &history, 0);
            let cold = cold(&store, tip, &history, mix(seed));
            assert_true(&g, &cold, &strict, &history);
            for (tick, n) in
                (0..cold.ticks()).flat_map(|t| g.nodes().unwrap().into_iter().map(move |n| (t, n)))
            {
                // Declarations change what runs and never what is on record.
                let cause = strict.cause(tick, n.id);
                assert_eq!(strict.provenance(tick, n.id), cause);
                assert_eq!(cold.provenance(tick, n.id), cause);
            }
            if warm.ticks() > 0 {
                // One result alone, first with an operation that may refuse.
                let (tick, id) = (r.next(warm.ticks()), 1 + r.next(NODES));
                if warm.demand(&g, tick, [id]).is_err() {
                    warm.operations().broken.store(NEVER, Ordering::Relaxed);
                    warm.demand(&g, tick, [id]).unwrap();
                }
                assert_eq!(warm.cause(tick, id).unwrap(), cold.cause(tick, id).unwrap());
                assert_eq!(warm.provenance(tick, id), cold.provenance(tick, id));
            }
            warm.operations().broken.store(NEVER, Ordering::Relaxed);
            // Some results may still be in doubt, and those are counted.
            let checked = warm.check(&g, 0..warm.ticks()).unwrap();
            assert_eq!(checked.mismatches, []);
            let places = g.nodes().unwrap().len() * warm.ticks() as usize;
            assert_eq!(checked.compared + checked.not_compared, places);
            if r.next(2) == 0 {
                warm.settle(&g).unwrap();
                let checked = warm.check(&g, 0..warm.ticks()).unwrap();
                assert!(checked.is_clean() && checked.compared == places);
                assert_same(&g, &warm, &cold);
            }
        }
    }
}

struct Bits;
impl Codec for Bits {
    type Value = Cell;
    fn version(&self) -> knotrail::Pin {
        knotrail::pin(b"two binary64, little endian")
    }
    fn encode(&self, v: &Cell) -> Vec<u8> {
        [v.out, v.state]
            .iter()
            .flat_map(|v| v.to_bits().to_le_bytes())
            .collect()
    }
    fn decode(&self, bytes: &[u8]) -> Option<Cell> {
        let (out, state) = bytes.split_at_checked(8)?;
        let read = |b: &[u8]| Some(f64::from_bits(u64::from_le_bytes(b.try_into().ok()?)));
        Some(Cell {
            out: read(out)?,
            state: read(state)?,
        })
    }
}
const NAME: &str = "main";
struct Place(PathBuf);
impl Place {
    fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir = env::temp_dir().join(format!("knotrail-compute-{}-{n}", process::id()));
        fs::create_dir(&dir).unwrap();
        Self(dir)
    }
    fn open(&self, capacity: u64) -> Shelf<Bits> {
        Shelf::open(&self.0.join("graph"), Bits, capacity)
    }
    fn sql(&self, sql: &str) -> usize {
        let db = rusqlite::Connection::open(self.0.join("graph")).unwrap();
        db.execute(sql, []).unwrap()
    }
}
impl Drop for Place {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
/// Save, forget everything and continue from the file.
fn through_a_file(
    s: &mut Session<Signals>,
    store: &Store<'_>,
    capacity: u64,
    place: &Place,
) -> Session<Signals> {
    let archive = place.open(capacity);
    archive.save(NAME, store, s).unwrap();
    assert!(archive.held() <= capacity);
    drop(archive);
    let archive = place.open(capacity);
    let resumed = archive.resume(
        NAME,
        Signals::new(s.operations().values),
        store,
        s.options().clone(),
    );
    resumed.unwrap().unwrap()
}

#[test]
fn an_opened_session_runs_only_what_the_file_lost() {
    let mut store = Store::new();
    let tip = circuit(&mut store);
    let g = Graph::open(&store, tip).unwrap();
    let [mut s, mut unsaved] = [(); 2].map(|()| {
        let mut s = Session::new(Signals::default(), &g, LIMITS).unwrap();
        for _ in 0..3 {
            s.observe(&g, [(2, cell(1.0))]).unwrap();
        }
        s
    });
    let place = Place::new();
    let resume = |archive: &Shelf<Bits>| {
        let resumed = archive.resume(NAME, Signals::default(), &store, LIMITS);
        resumed.unwrap().unwrap()
    };
    let archive = place.open(1 << 20);
    assert!(archive
        .resume(NAME, Signals::default(), &store, LIMITS)
        .unwrap()
        .is_none());
    archive.save(NAME, &store, &mut s).unwrap();

    let mut intact = resume(&archive);
    let trace = intact.settle(&g).unwrap();
    assert_eq!(ran(&intact), 0);
    assert!(trace.events().next().is_none(), "all of it holds");
    assert_same(&g, &intact, &s);

    // Damage costs a rerun, is counted, and the next save repairs it.
    assert!(place.sql("UPDATE knotrail_result SET value=randomblob(16) WHERE number=2") == 1);
    let mut damaged = resume(&archive);
    damaged.settle(&g).unwrap();
    assert_eq!((ran(&damaged), archive.sessions.rejected() > 0), (1, true));
    assert_same(&g, &damaged, &s);
    archive.save(NAME, &store, &mut damaged).unwrap();
    let met = archive.sessions.rejected();
    let mut repaired = resume(&archive);
    repaired.settle(&g).unwrap();
    assert_eq!((ran(&repaired), archive.sessions.rejected()), (0, met));

    // Without any saved result everything runs, and nothing else differs.
    let other = Place::new();
    let empty = other.open(0);
    empty.save(NAME, &store, &mut unsaved).unwrap();
    assert_eq!(empty.held(), 0);
    let mut lost = resume(&empty);
    lost.settle(&g).unwrap();
    assert!(ran(&lost) > 0);
    assert_same(&g, &lost, &s);

    // Evidence is not a cache. Damage to it is refused.
    place.sql("UPDATE knotrail_log SET entry=zeroblob(length(entry))");
    assert!(archive
        .resume(NAME, Signals::default(), &store, LIMITS)
        .is_err());
}
#[test]
fn released_results_return_when_they_are_needed() {
    let mut store = Store::new();
    let tip = circuit(&mut store);
    let g = Graph::open(&store, tip).unwrap();
    let limits = Options {
        remembered: 0,
        ..LIMITS
    };
    let mut s = Session::new(Signals::default(), &g, limits).unwrap();
    for i in 0..5 {
        s.observe(&g, [(1, cell(f64::from(i)))]).unwrap();
    }
    let latest = out(&s, 4, 4);
    s.release(&g, 4).unwrap();
    assert!(s.value(3, 4).is_none());
    assert_eq!(out(&s, 4, 4), latest);
    // The next tick needs the latch as it was at tick 4, and nothing older.
    let runs = ran(&s);
    s.observe(&g, []).unwrap();
    assert!(ran(&s) - runs <= 5);
    s.demand(&g, 1, [4]).unwrap();
    s.settle(&g).unwrap();
    let mut observations: Vec<_> = (0..5).map(|i| vec![(1, f64::from(i))]).collect();
    observations.push(vec![]);
    let history = History {
        observations,
        replaced: BTreeMap::new(),
    };
    assert_same(&g, &s, &cold(&store, tip, &history, 0));
}
