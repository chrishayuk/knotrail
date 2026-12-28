#![cfg(all(feature = "compute", feature = "sqlite"))]
//! Operations that edit the graph they run on. Every warm result, cause and
//! learned commit must equal a cold run and a plain recursive evaluation.
#[path = "learning/history.rs"]
mod history;
mod learning;
#[path = "random/xorshift.rs"]
mod random;
#[path = "saved/shelf.rs"]
mod shelf;

use history::{cold, mix, start, History, Refused, NOBODY, NODES};
use knotrail::{compute::*, ordered2::*, Pin};
use learning::{base, build, Toy, LEARNED, LIMITS};
use random::Random;
use shelf::Shelf;
use std::{
    collections::BTreeMap,
    env, fs,
    path::PathBuf,
    process,
    sync::atomic::{AtomicU64, Ordering},
};

/// The meaning of an evolution, without the engine. Graphs come from plain
/// commits and values from plain recursion.
fn plain(store: &mut Store<'_>, base: Pin, history: &History) -> Vec<(Pin, BTreeMap<u64, f64>)> {
    let ops = Toy::default();
    let mut ticks: Vec<(Pin, BTreeMap<u64, f64>)> = vec![];
    let mut pin = base;
    for tick in 0..history.observations.len() as u64 {
        let mut edits = vec![];
        let mut now = BTreeMap::new();
        let g = Graph::open(store, pin).unwrap();
        for node in g.nodes().unwrap() {
            let v = value(&ops, &g, history, &ticks, &mut now, (tick, node.id));
            if ops.is_editor(&node) {
                edits.extend(ops.edits(&node, &v));
            }
        }
        ticks.push((pin, now));
        if !edits.is_empty() {
            pin = build(store, &[pin], &edits);
        }
    }
    ticks.push((pin, BTreeMap::new()));
    ticks
}
fn value(
    ops: &Toy,
    g: &Graph<'_>,
    history: &History,
    past: &[(Pin, BTreeMap<u64, f64>)],
    now: &mut BTreeMap<u64, f64>,
    (tick, id): (u64, u64),
) -> f64 {
    let known = history.replaced.get(&(tick, id)).or(now.get(&id));
    if let Some(v) = known.copied() {
        now.insert(id, v);
        return v;
    }
    let row = g.row(id).unwrap();
    let mut values = vec![];
    for edge in row.uses() {
        values.push(match ops.delay(edge) {
            0 => Some(value(ops, g, history, past, now, (tick, edge.target))),
            delay => tick
                .checked_sub(delay)
                .and_then(|at| past[at as usize].1.get(&edge.target).copied()),
        });
    }
    let inputs: Vec<_> = row
        .uses()
        .iter()
        .zip(&values)
        .map(|(edge, value)| {
            let read = value.as_ref().map_or(Read::BeforeStart, Read::Value);
            Input::new(*edge, read, None)
        })
        .collect();
    let given = history.observations[tick as usize].iter().rev();
    let observed = given.clone().find(|(node, _)| *node == id).map(|(_, v)| v);
    let node = g.get(id).unwrap();
    let call = Call::new(node, &inputs, observed);
    let v = ops.run(call).unwrap();
    now.insert(id, v);
    v
}
/// Compare everything, including that nothing exists where nothing should.
fn assert_true(store: &mut Store<'_>, e: &Evolution<Toy>, base: Pin, history: &History) {
    let ticks = plain(store, base, history);
    let s = e.session();
    assert_eq!(s.ticks() as usize + 1, ticks.len());
    assert_eq!(s.revision(), ticks[ticks.len() - 1].0);
    for (tick, (pin, values)) in (0..s.ticks()).zip(&ticks) {
        assert_eq!(s.revision_at(tick), Some(*pin), "graph at tick {tick}");
        for id in 0..=2 * LEARNED + NODES {
            let bits = |v: Option<&f64>| v.map(|v| v.to_bits());
            let (is, should) = (bits(s.value(tick, id)), bits(values.get(&id)));
            assert_eq!(is, should, "node {id} tick {tick}");
        }
    }
}
fn assert_same(a: &Evolution<Toy>, b: &Evolution<Toy>) {
    let (a, b) = (a.session(), b.session());
    assert_eq!((a.ticks(), a.revision()), (b.ticks(), b.revision()));
    for tick in 0..a.ticks() {
        for id in 0..=2 * LEARNED + NODES {
            assert_eq!(
                a.cause(tick, id),
                b.cause(tick, id),
                "node {id} tick {tick}"
            );
            assert_eq!(a.provenance(tick, id), b.provenance(tick, id));
        }
    }
}
/// Whatever uses depend on, the record is that of a run in which all of them
/// depend on history.
fn assert_recorded(e: &Evolution<Toy>, strict: &Evolution<Toy>) {
    let (e, strict) = (e.session(), strict.session());
    for tick in 0..e.ticks() {
        for id in 0..=2 * LEARNED + NODES {
            assert_eq!(e.provenance(tick, id), strict.cause(tick, id));
        }
    }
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
const NAME: &str = "main";
/// Save, forget the learned graphs and derive them again from the first.
fn through_a_file(
    store: &Store<'_>,
    e: &mut Evolution<Toy>,
    base: Pin,
    room: u64,
    dir: &Directory,
) -> Evolution<Toy> {
    let open = || Shelf::open(&dir.0.join("graph"), Bits, room);
    open().save_evolution(NAME, store, e).unwrap();
    let mut fresh = only(store, base);
    let ops = Toy::new(e.session().operations().values);
    let resumed = open().resume_evolution(NAME, ops, &mut fresh, e.session().options().clone());
    let resumed = resumed.unwrap().unwrap();
    // A plain session must not pass for one that learns.
    let as_session = open().resume(NAME, Toy::default(), store, LIMITS);
    assert!(as_session.is_err());
    resumed
}
/// Where one evolution is saved again and again.
struct Directory(PathBuf);
impl Directory {
    fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir = env::temp_dir().join(format!("knotrail-evolution-{}-{n}", process::id()));
        fs::create_dir(&dir).unwrap();
        Self(dir)
    }
}
impl Drop for Directory {
    fn drop(&mut self) {
        _ = fs::remove_dir_all(&self.0);
    }
}
fn only(store: &Store<'_>, base: Pin) -> Store<'static> {
    let packed = compact(store, &[base], 1 << 20).unwrap();
    let mut fresh = Store::new();
    fresh
        .attach(packed.bytes().to_vec(), packed.pin(), Verify::Now)
        .unwrap();
    fresh
}
/// Try with an operation that may refuse, then without. A refusal must leave
/// no trace, which the comparison after each step would show.
fn retry<T>(
    e: &mut Evolution<Toy>,
    mut call: impl FnMut(&mut Evolution<Toy>) -> Result<T, Refused>,
) {
    let before = (e.session().ticks(), e.session().revision());
    if call(e).is_err() {
        assert_eq!((e.session().ticks(), e.session().revision()), before);
        e.session()
            .operations()
            .broken
            .store(NOBODY, Ordering::Relaxed);
        assert!(call(e).is_ok());
    }
    e.session()
        .operations()
        .broken
        .store(NOBODY, Ordering::Relaxed);
}
fn random_history(seed: u64, steps: u64) {
    let mut r = Random(seed * 7919);
    let mut store = Store::new();
    let bases = [0.0, 1.0].map(|extra| build(&mut store, &[], &base(extra)));
    let mut first = bases[0];
    let mut history = History::default();
    let g = Graph::open(&store, first).unwrap();
    let mut warm = Evolution::new(Toy::new(mix(seed)), &g, LIMITS).unwrap();
    let dir = Directory::new();
    for _ in 0..steps {
        warm.change_options(|o| {
            o.workers = 1 + r.next(3) as usize;
            o.remembered = [0, 100, 1 << 16][r.next(3) as usize];
        });
        warm.change_options(|o| {
            o.evaluation = [Evaluation::Eager, Evaluation::OnDemand][r.next(2) as usize]
        });
        let ticks = history.observations.len() as u64;
        if r.next(6) == 0 {
            warm.release(&store, r.next(ticks + 1)).unwrap();
        }
        if r.next(6) == 0 {
            // The evolution continues where only the first commit exists.
            let room = [0, 200, 1 << 20][r.next(3) as usize];
            warm = through_a_file(&store, &mut warm, first, room, &dir);
            store = only(&store, first);
            for base in bases {
                let edits = base_edits(base == bases[1]);
                assert_eq!(build(&mut store, &[], &edits), base);
            }
            // Bring back what the evolution runs on.
            plain(&mut store, first, &history);
        }
        let broken = [NOBODY, 1 + r.next(NODES), LEARNED + 4][r.next(3) as usize];
        let ops = warm.session().operations();
        ops.broken.store(broken, Ordering::Relaxed);
        let choice = r.next(8);
        if choice < 2 && ticks > 0 {
            let at = (r.next(ticks), 1 + r.next(NODES));
            let value = (r.next(3) > 0).then(|| r.number());
            retry(&mut warm, |e| e.intervene(&mut store, at.0, at.1, value));
            match value {
                Some(v) => _ = history.replaced.insert(at, v),
                None => _ = history.replaced.remove(&at),
            }
        } else if choice == 2 {
            first = bases[r.next(2) as usize];
            retry(&mut warm, |e| e.rebase(&mut store, first));
        } else {
            let values: Vec<_> = (0..r.next(4))
                .map(|_| (1 + r.next(2), r.number()))
                .collect();
            retry(&mut warm, |e| e.observe(&mut store, values.iter().copied()));
            history.observations.push(values);
        }
        if r.next(3) > 0 {
            continue;
        }
        warm.settle(&store).unwrap();
        assert_true(&mut store, &warm, first, &history);
        assert_same(&warm, &cold(&store, first, &history, mix(seed)).unwrap());
        assert_recorded(&warm, &cold(&store, first, &history, 0).unwrap());
        let ticks = 0..warm.session().ticks();
        assert!(warm.check(&store, ticks).unwrap().is_clean());
    }
}
fn base_edits(is_second: bool) -> Vec<Edit> {
    base(if is_second { 1.0 } else { 0.0 })
}

#[test]
fn random_learning_histories_match_cold_runs_and_plain_recursion() {
    (1..=16).for_each(|seed| random_history(seed, 40));
}
#[test]
#[ignore = "slow"]
fn many_more_random_learning_histories() {
    (1000..1300).for_each(|seed| random_history(seed, 60));
}
#[test]
fn an_edit_holds_from_the_next_tick_and_never_before() {
    let mut store = Store::new();
    let (first, mut e) = start(&mut store);
    // 0.125 makes learner 4 create a sum, and learner 7 stays quiet at zero.
    let learned = e.observe(&mut store, [(1, 0.125), (2, -0.375)]).unwrap();
    assert_eq!(learned.commits.len(), 1);
    assert_eq!(e.session().revision_at(0), Some(first));
    assert_eq!(e.session().revision(), learned.commits[0].pin());
    assert_eq!(e.session().value(0, LEARNED + 4), None);
    e.observe(&mut store, []).unwrap();
    assert!(e.session().value(1, LEARNED + 4).is_some());
    assert_eq!(e.session().value(0, LEARNED + 4), None);
}
#[test]
fn the_tick_after_a_learned_edit_has_no_revision_before_it_ran() {
    let mut store = Store::new();
    let (first, mut e) = start(&mut store);
    assert_eq!(e.session().revision_at(0), None);
    e.observe(&mut store, [(1, 0.125), (2, -0.375)]).unwrap();
    let learned = e.session().revision();
    assert_ne!(learned, first);
    assert_eq!(e.session().revision_at(0), Some(first));
    assert_eq!(e.session().revision_at(1), None);
    e.observe(&mut store, []).unwrap();
    assert_eq!(e.session().revision_at(1), Some(learned));
    assert_eq!(e.session().revision_at(2), None);
}
#[test]
fn changing_what_was_learned_changes_every_later_graph_and_can_be_undone() {
    let mut store = Store::new();
    let (first, mut e) = start(&mut store);
    let quiet = [(1, 0.0), (2, -0.25)];
    e.observe(&mut store, [(1, 0.125), (2, -0.25)]).unwrap();
    for _ in 0..3 {
        e.observe(&mut store, quiet).unwrap();
    }
    let tip = e.session().revision();
    let cause = e.session().cause(3, LEARNED + 4);
    assert!(cause.is_some());
    e.intervene(&mut store, 0, 4, Some(0.0)).unwrap();
    assert_ne!(e.session().revision(), tip);
    assert_eq!(e.session().value(3, LEARNED + 4), None);
    let mut history = History::default();
    history.observations.push(vec![(1, 0.125), (2, -0.25)]);
    history.observations.extend(vec![quiet.to_vec(); 3]);
    history.replaced.insert((0, 4), 0.0);
    assert_true(&mut store, &e, first, &history);

    let runs = e.session().operations().runs.load(Ordering::Relaxed);
    e.intervene(&mut store, 0, 4, None).unwrap();
    assert_eq!(e.session().revision(), tip);
    assert_eq!(e.session().cause(3, LEARNED + 4), cause);
    assert_eq!(e.session().operations().runs.load(Ordering::Relaxed), runs);
}
#[test]
fn a_refused_observation_leaves_nothing_for_a_different_one_to_find() {
    let mut store = Store::new();
    let (first, mut e) = start(&mut store);
    e.observe(&mut store, []).unwrap();
    // Learner 4 reads the new value before occurrence 3 refuses.
    let ops = e.session().operations();
    ops.broken.store(3, Ordering::Relaxed);
    assert!(e.observe(&mut store, [(1, 0.625)]).is_err());
    let ops = e.session().operations();
    ops.broken.store(NOBODY, Ordering::Relaxed);
    e.observe(&mut store, []).unwrap();
    let history = History {
        observations: vec![vec![]; 2],
        ..History::default()
    };
    assert_true(&mut store, &e, first, &history);
}
/// Everything a caller can see of one call.
type Account = (Vec<(u64, u64, Outcome)>, Vec<Pin>);
fn account(evolved: Result<Evolved, Refused>) -> Result<Account, String> {
    let evolved = evolved.map_err(|refused| format!("{refused:?}"))?;
    let commits = evolved.commits.iter().map(Commit::pin).collect();
    Ok((evolved.trace.events().collect(), commits))
}
#[test]
fn the_number_of_workers_changes_nothing_that_can_be_seen() {
    let run = |workers| {
        let mut store = Store::new();
        let (_, mut e) = start(&mut store);
        e.change_options(|o| {
            o.workers = workers;
        });
        let mut r = Random(97);
        let mut seen = vec![];
        for tick in 0..40 {
            let broken = [NOBODY, NOBODY, 1 + r.next(NODES)][r.next(3) as usize];
            let ops = e.session().operations();
            ops.broken.store(broken, Ordering::Relaxed);
            let values = [(1, r.number()), (2, r.number())];
            seen.push(account(e.observe(&mut store, values)));
            if tick % 5 == 4 && e.session().ticks() > 0 {
                let at = (r.next(e.session().ticks()), 1 + r.next(NODES));
                let value = Some(r.number());
                seen.push(account(e.intervene(&mut store, at.0, at.1, value)));
            }
        }
        seen
    };
    let one = run(1);
    assert!(one.iter().any(Result::is_err));
    assert!(one.iter().flatten().any(|(_, commits)| !commits.is_empty()));
    for workers in [2, 3, 8, 64] {
        assert!(run(workers) == one, "{workers} workers");
    }
}
#[test]
fn two_evolved_graphs_merge_and_learning_continues_from_the_result() {
    let mut store = Store::new();
    let first = build(&mut store, &[], &base(0.0));
    let mut tips = vec![];
    // Learner 4 acts in one branch and learner 7 in the other.
    for script in [[(1, 0.125), (2, -0.375)], [(1, 0.0), (2, 0.0)]] {
        let g = Graph::open(&store, first).unwrap();
        let mut e = Evolution::new(Toy::default(), &g, LIMITS).unwrap();
        e.observe(&mut store, script).unwrap();
        tips.push(e.session().revision());
    }
    let Merged::Clean(merged) = merge(&store, tips[0], tips[1], 100).unwrap() else {
        panic!("the learners changed different occurrences");
    };
    let merged = merged.admit(&mut store).unwrap();
    let g = Graph::open(&store, merged).unwrap();
    assert!([4, 7]
        .iter()
        .all(|learner| g.get(LEARNED + learner).is_ok()));

    let mut e = Evolution::new(Toy::default(), &g, LIMITS).unwrap();
    let mut history = History::default();
    let mut r = Random(5);
    for _ in 0..6 {
        let values = vec![(1, r.number()), (2, r.number())];
        e.observe(&mut store, values.clone()).unwrap();
        history.observations.push(values);
    }
    e.intervene(&mut store, 1, 1, Some(0.125)).unwrap();
    history.replaced.insert((1, 1), 0.125);
    assert_true(&mut store, &e, merged, &history);
    // The same evidence can also be learned again from either side alone.
    e.rebase(&mut store, tips[0]).unwrap();
    assert_true(&mut store, &e, tips[0], &history);
}
#[test]
fn a_refused_correction_does_not_need_its_graphs_later() {
    let mut store = Store::new();
    let (_, mut e) = start(&mut store);
    let mut history = History::default();
    for _ in 0..3 {
        let quiet = vec![(1, 0.0), (2, -0.375)];
        e.observe(&mut store, quiet.clone()).unwrap();
        history.observations.push(quiet);
    }
    // 0.5 makes learner 4 create another learner, which then refuses.
    let ops = e.session().operations();
    ops.broken.store(LEARNED + 4, Ordering::Relaxed);
    assert!(e.intervene(&mut store, 0, 4, Some(0.5)).is_err());
    let ops = e.session().operations();
    ops.broken.store(NOBODY, Ordering::Relaxed);
    // This store never held the graph with that learner.
    let mut fresh = Store::new();
    build(&mut fresh, &[], &base(0.0));
    let other = build(&mut fresh, &[], &base(1.0));
    e.rebase(&mut fresh, other).unwrap();
    assert_true(&mut fresh, &e, other, &history);
}
#[test]
fn a_resumed_evolution_derives_its_graphs_without_running_anything() {
    let mut store = Store::new();
    let (first, mut e) = start(&mut store);
    for n in 0..12 {
        e.observe(&mut store, [(1, n as f64 / 8.0)]).unwrap();
    }
    assert_ne!(e.session().revision(), first);
    let mut resumed = through_a_file(&store, &mut e, first, 1 << 20, &Directory::new());
    resumed.settle(&store).unwrap();
    assert_same(&resumed, &e);
    let ops = resumed.session().operations();
    assert_eq!(ops.runs.load(Ordering::Relaxed), 0);
}
#[test]
fn learned_commits_publish_to_a_repository_in_order() {
    let dir = env::temp_dir().join(format!("knotrail-learned-{}", process::id()));
    fs::create_dir(&dir).unwrap();
    let mut repo = Repository::create(&dir.join("graph"), Durability::Device).unwrap();
    let mut store = Store::new();
    let first = commit(&store, &[], &base(0.0)).unwrap();
    repo.publish(NAME, &first, &[]).unwrap();
    let pin = first.admit(&mut store).unwrap();
    let g = Graph::open(&store, pin).unwrap();
    let mut e = Evolution::new(Toy::default(), &g, LIMITS).unwrap();
    for n in 0..12 {
        let evolved = e.observe(&mut store, [(1, n as f64 / 8.0)]).unwrap();
        for commit in &evolved.commits {
            repo.publish(NAME, commit, &[]).unwrap();
        }
    }
    let loaded = repo.load(Verify::Now).unwrap();
    let head = repo.head(NAME).unwrap().unwrap();
    assert_eq!(head, e.session().revision());
    audit(&loaded, head).unwrap();
    fs::remove_dir_all(&dir).unwrap();
}
