#![cfg(all(feature = "compute", feature = "sqlite"))]
//! A session that rests on an index is the one that asked about everything, and
//! it asks nobody when it opens.
mod indexed;
#[path = "saved/shelf.rs"]
mod shelf;

use indexed::*;
use knotrail::{
    compute::{Codec, DeclaredIndex, Evaluation, Evolution, Options, Refusal, Session, Status},
    ordered2::{compact, Body, Edit, Graph, Store, Value, Verify},
    Error, Id, Pin,
};
use shelf::Shelf;
use std::{
    collections::{BTreeMap, BTreeSet},
    env, fs,
    path::PathBuf,
    process,
    sync::atomic::{AtomicU64, Ordering::Relaxed},
};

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
struct Directory(PathBuf);
impl Directory {
    fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let n = NEXT.fetch_add(1, Relaxed);
        let dir = env::temp_dir().join(format!("knotrail-index-{}-{n}", process::id()));
        fs::create_dir(&dir).unwrap();
        Self(dir)
    }
    fn archive(&self) -> Shelf<Numbers> {
        Shelf::open(&self.0.join("graph"), Numbers, 1 << 20)
    }
}
impl Drop for Directory {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
fn with(index: Option<Pin>, evaluation: Evaluation) -> Options {
    Options {
        index,
        evaluation,
        ..LIMITS
    }
}
fn index_of(store: &mut Store<'_>, tip: Pin) -> Pin {
    let graph = Graph::open(store, tip).unwrap();
    let index = DeclaredIndex::build(&Desk::default(), &graph).unwrap();
    index.admit(store).unwrap()
}
type Call<'c> = dyn Fn(&mut Session<Desk>) -> Result<(), Refusal<()>> + 'c;
/// What stands at a place.
#[derive(Debug, PartialEq)]
enum Stands {
    Value(u64),
    Pending,
    /// It was there when the session was saved, and nobody has asked for it since.
    Lost,
}
type Seen = BTreeMap<(u64, Id), (Stands, Option<Pin>, Option<Pin>)>;
fn seen(session: &Session<Desk>, ids: &BTreeSet<Id>) -> Seen {
    let places = (0..session.ticks()).flat_map(|t| ids.iter().map(move |id| (t, *id)));
    let look = |(tick, id): (u64, Id)| {
        let value = match session.status(tick, id)? {
            Status::Value(value) => Stands::Value(*value),
            Status::Pending(_) => Stands::Pending,
            Status::Lost => Stands::Lost,
        };
        let pins = (session.cause(tick, id), session.provenance(tick, id));
        Some(((tick, id), (value, pins.0, pins.1)))
    };
    places.filter_map(look).collect()
}
fn ids_of(graph: &Graph<'_>) -> Vec<Id> {
    graph.nodes().unwrap().iter().map(|node| node.id).collect()
}
fn supplied(random: &mut Random, ids: &[Id]) -> Vec<(Id, u64)> {
    let count = random.draw() % 3;
    let one = |_| (ids[random.draw() as usize % ids.len()], random.draw() % 9);
    (0..count).map(one).collect()
}
#[test]
fn a_session_with_an_index_never_differs_from_one_without() {
    let (mut resumed, mut refused, mut stopped) = (0, 0, 0);
    for seed in 1..80 {
        let (mut random, mut store) = (Random(seed), Store::new());
        let evaluation = match seed % 3 {
            0 => Evaluation::OnDemand,
            _ => Evaluation::Eager,
        };
        let mut tip = build(&mut store, &[], &first(&mut random));
        let mut index = index_of(&mut store, tip);
        let files = [Directory::new(), Directory::new()];
        let ops = Desk::default();
        let graph = Graph::open(&store, tip).unwrap();
        let mut plain = Session::new(Desk::default(), &graph, with(None, evaluation)).unwrap();
        let mut with_index =
            Session::new(ops.clone(), &graph, with(Some(index), evaluation)).unwrap();
        assert_eq!((ops.asked(), with_index.is_indexed()), (0, true));
        assert_eq!(with_index.spent().physical.reads, 0);
        let mut ever: BTreeSet<Id> = ids_of(&graph).into_iter().collect();
        let mut given = BTreeSet::new();
        for _ in 0..30 {
            let ids = ids_of(&Graph::open(&store, tip).unwrap());
            let id = ids[random.draw() as usize % ids.len()];
            let tick = random.draw() % plain.ticks().max(1);
            let kind = random.draw() % 13;
            let next = match kind {
                3..=5 | 9 => {
                    let edits = {
                        let graph = Graph::open(&store, tip).unwrap();
                        edits(&mut random, &graph, &given)
                    };
                    build(&mut store, &[tip], &edits)
                }
                _ => tip,
            };
            let graph = Graph::open(&store, tip).unwrap();
            let after = Graph::open(&store, next).unwrap();
            let values = supplied(&mut random, &ids);
            let value = Some(random.draw() % 9).filter(|value| *value > 2);
            let mut both = |run: &Call| {
                let (one, other) = (run(&mut plain), run(&mut with_index));
                assert_eq!(one, other);
                assert_eq!(plain.spent(), with_index.spent());
                refused += usize::from(one.is_err());
                one
            };
            match kind {
                0..=2 => {
                    given.extend(values.iter().map(|(id, _)| *id));
                    both(&|s| s.observe(&graph, values.clone()).map(|_| ())).unwrap();
                }
                3..=5 => {
                    both(&|s| s.revise(&after).map(|_| ())).unwrap();
                    let opened = DeclaredIndex::open(&store, index).unwrap();
                    let followed = opened.follow(&ops, &graph, &after).unwrap();
                    index = followed.admit(&mut store).unwrap();
                    tip = next;
                    ever.extend(ids_of(&Graph::open(&store, tip).unwrap()));
                }
                6 => {
                    given.insert(id);
                    _ = both(&|s| s.intervene(&graph, tick, id, value).map(|_| ()));
                }
                7 => {
                    _ = both(&|s| match value {
                        Some(_) => s.withdraw(&graph, tick, id).map(|_| ()),
                        None => s.reinstate(&graph, tick, id).map(|_| ()),
                    });
                }
                8 => _ = both(&|s| s.demand(&graph, tick, [id]).map(|_| ())),
                // What a probe learns stays, and what it did does not.
                9 => {
                    _ = both(&|s| {
                        s.probe(|probe| {
                            probe.revise(&after)?;
                            let there = |(id, _): &(Id, u64)| after.get(*id).is_ok();
                            let values = values.iter().copied().filter(there);
                            probe.observe(&after, values).map(|_| ())
                        })
                    });
                }
                10 => {
                    if random.draw() % 2 == 0 && evaluation == Evaluation::Eager {
                        both(&|s| s.settle(&graph).map(|_| ())).unwrap();
                        stopped += 1;
                        both(&|s| s.skip_provenance(&graph).map(|_| ())).unwrap();
                    } else {
                        both(&|s| s.trace_provenance(&graph).map(|_| ())).unwrap();
                    }
                }
                11 => {
                    let archives = files.each_ref().map(Directory::archive);
                    archives[0].save("main", &store, &mut plain).unwrap();
                    archives[1].save("main", &store, &mut with_index).unwrap();
                    let options = [with(None, evaluation), with(Some(index), evaluation)];
                    let [one, other] = options;
                    let again = Desk::default();
                    let found = archives[0].resume("main", Desk::default(), &store, one);
                    plain = found.unwrap().unwrap();
                    let found = archives[1].resume("main", again.clone(), &store, other);
                    with_index = found.unwrap().unwrap();
                    assert_eq!((again.asked(), with_index.is_indexed()), (0, true));
                    resumed += 1;
                }
                _ if random.draw() % 4 == 0 => {
                    with_index.forget_index(&graph).unwrap();
                    assert!(!with_index.is_indexed());
                }
                _ => {
                    // Results that were not computed yet are not compared.
                    let ticks = 0..plain.ticks();
                    let checked = plain.check(&graph, ticks.clone()).unwrap();
                    assert_eq!(checked.mismatches, []);
                    assert_eq!(with_index.check(&graph, ticks), Ok(checked));
                }
            }
            assert_eq!(
                seen(&plain, &ever),
                seen(&with_index, &ever),
                "{seed} {kind}"
            );
        }
    }
    assert!(
        resumed > 100 && refused > 30 && stopped > 15,
        "{resumed} {refused} {stopped}"
    );
}
/// Every tick runs on a graph of its own, and the index is that of the first.
#[test]
fn an_evolution_with_an_index_never_differs_from_one_without() {
    let (mut resumed, mut learned) = (0, 0);
    for seed in 1..60 {
        let (mut random, mut store) = (Random(seed), Store::new());
        let mut base = build(&mut store, &[], &first(&mut random));
        let mut index = index_of(&mut store, base);
        let files = [Directory::new(), Directory::new()];
        let ops = Desk::default();
        let graph = Graph::open(&store, base).unwrap();
        let options = |index| with(index, Evaluation::Eager);
        let mut plain = Evolution::new(Desk::default(), &graph, options(None)).unwrap();
        let mut other = Evolution::new(ops.clone(), &graph, options(Some(index))).unwrap();
        assert_eq!((ops.asked(), other.session().is_indexed()), (0, true));
        let mut given = BTreeSet::new();
        for _ in 0..14 {
            let ids = ids_of(&Graph::open(&store, base).unwrap());
            let id = ids[random.draw() as usize % ids.len()];
            let tick = random.draw() % plain.session().ticks().max(1);
            let value = Some(random.draw() % 9).filter(|value| *value > 2);
            let (one, two) = match random.draw() % 8 {
                0..=3 => {
                    let values = supplied(&mut random, &ids);
                    given.extend(values.iter().map(|(id, _)| *id));
                    let one = plain.observe(&mut store, values.clone());
                    (one, other.observe(&mut store, values))
                }
                4 | 5 => {
                    let one = plain.intervene(&mut store, tick, id, value);
                    (one, other.intervene(&mut store, tick, id, value))
                }
                6 => {
                    let edits = {
                        let graph = Graph::open(&store, base).unwrap();
                        edits(&mut random, &graph, &given)
                    };
                    let next = build(&mut store, &[base], &edits);
                    let one = plain.rebase(&mut store, next);
                    if one.is_ok() {
                        base = next;
                        index = index_of(&mut store, base);
                    }
                    (one, other.rebase(&mut store, next))
                }
                _ => {
                    let archives = files.each_ref().map(Directory::archive);
                    archives[0]
                        .save_evolution("main", &store, &mut plain)
                        .unwrap();
                    archives[1]
                        .save_evolution("main", &store, &mut other)
                        .unwrap();
                    let found = archives[0].resume_evolution(
                        "main",
                        ops.clone(),
                        &mut store,
                        options(None),
                    );
                    plain = found.unwrap().unwrap();
                    let options = options(Some(index));
                    let found =
                        archives[1].resume_evolution("main", ops.clone(), &mut store, options);
                    other = found.unwrap().unwrap();
                    assert!(other.session().is_indexed());
                    resumed += 1;
                    let one = plain.settle(&store).map(|_| Default::default());
                    (one, other.settle(&store).map(|_| Default::default()))
                }
            };
            let pins = |evolved: Result<knotrail::compute::Evolved, Refusal<()>>| {
                evolved.map(|e| e.commits.iter().map(|c| c.pin()).collect::<Vec<_>>())
            };
            let (one, two) = (pins(one), pins(two));
            assert_eq!(one, two);
            learned += one.map_or(0, |pins| pins.len());
            assert_eq!(
                plain.session().spent().logical,
                other.session().spent().logical
            );
            let ids: BTreeSet<Id> = (1..=2 * NODES).chain(MOVED..MOVED + 2 * NODES).collect();
            assert_eq!(
                seen(plain.session(), &ids),
                seen(other.session(), &ids),
                "{seed}"
            );
        }
    }
    assert!(resumed > 40 && learned > 150, "{resumed} {learned}");
}
/// A small graph in which every answer matters: 3 reads 2 of the tick before,
/// 4 watches what 5 has.
fn small(store: &mut Store<'_>) -> Pin {
    let nothing = |id| put(id, [0, 0], 0, false);
    let edits = [
        nothing(1),
        nothing(2),
        nothing(3),
        put(4, [0, 0], 3, false),
        put(5, [3, 0], 0, false),
        Edit::SetRow(2, vec![wire(20, 1, 0, false)]),
        Edit::SetRow(3, vec![wire(30, 2, 1, false)]),
    ];
    build(store, &[], &edits)
}
#[test]
fn operations_that_changed_without_a_version_are_refused_when_they_run() {
    let mut store = Store::new();
    let tip = small(&mut store);
    let index = index_of(&mut store, tip);
    let graph = Graph::open(&store, tip).unwrap();
    for (slip, node) in [(Slip::Delay, 3), (Slip::Topics, 5), (Slip::Watches, 4)] {
        let ops = Desk {
            slip: Some(slip),
            ..Desk::default()
        };
        let options = with(Some(index), Evaluation::OnDemand);
        let mut session = Session::new(ops, &graph, options).unwrap();
        session.observe(&graph, []).unwrap();
        // The others run.
        for id in 1..=5 {
            let ran = session.demand(&graph, 0, [id]).map(|_| ());
            let expected = match id == node {
                true => Err(Refusal::Redeclared { node, tick: 0 }),
                false => Ok(()),
            };
            assert_eq!(ran, expected, "{slip:?}");
            assert_eq!(session.value(0, id).is_some(), id != node);
        }
        // An edit that is taken back does not hide it.
        let edits = [
            put(node, [1, 0], 2, false),
            Edit::SetRow(node, vec![wire(90, 1, 2, false)]),
        ];
        let mut other = Store::new();
        let whole = compact(&store, &[tip], 9).unwrap();
        other
            .attach(whole.bytes().to_vec(), whole.pin(), Verify::Now)
            .unwrap();
        let kept = DeclaredIndex::open(&store, index)
            .unwrap()
            .extract()
            .unwrap();
        other
            .attach(kept.bytes().to_vec(), kept.pin(), Verify::Now)
            .unwrap();
        let next = build(&mut other, &[tip], &edits);
        let (graph, next) = (
            Graph::open(&other, tip).unwrap(),
            Graph::open(&other, next).unwrap(),
        );
        session
            .probe(|probe| probe.revise(&next).map(|_| ()))
            .unwrap();
        let ran = session.demand(&graph, 0, [node]).map(|_| ());
        assert_eq!(ran, Err(Refusal::Redeclared { node, tick: 0 }));
    }
}
/// What did not run is not asked about, and a check asks about it.
#[test]
fn a_check_covers_what_does_not_run() {
    let mut store = Store::new();
    let tip = small(&mut store);
    let index = index_of(&mut store, tip);
    let graph = Graph::open(&store, tip).unwrap();
    let file = Directory::new();
    let options = with(Some(index), Evaluation::Eager);
    let mut session = Session::new(Desk::default(), &graph, options.clone()).unwrap();
    session.observe(&graph, []).unwrap();
    file.archive().save("main", &store, &mut session).unwrap();
    let slipped = Desk {
        slip: Some(Slip::Topics),
        ..Desk::default()
    };
    let found = file.archive().resume("main", slipped, &store, options);
    let mut session = found.unwrap().unwrap();
    session.settle(&graph).unwrap();
    assert_eq!(session.spent().physical.operations, 0);
    let refusal = Refusal::Redeclared { node: 5, tick: 0 };
    assert_eq!(session.check(&graph, [0]), Err(refusal));
}
#[test]
fn an_index_that_does_not_fit_is_not_used() {
    let mut store = Store::new();
    let tip = small(&mut store);
    let index = index_of(&mut store, tip);
    let next = build(&mut store, &[tip], &[put(1, [2, 0], 0, false)]);
    let graph = Graph::open(&store, tip).unwrap();
    let after = Graph::open(&store, next).unwrap();
    let new = Desk {
        is_new: true,
        ..Desk::default()
    };
    let old = Desk::default();
    for (ops, graph, index) in [
        (&new, &graph, index),
        (&old, &after, index),
        (&old, &graph, tip),
        (&old, &graph, [9; 32]),
    ] {
        let before = ops.asked();
        let options = with(Some(index), Evaluation::Eager);
        let mut session = Session::new(ops.clone(), graph, options).unwrap();
        assert_eq!((session.is_indexed(), ops.asked() - before), (false, 5));
        session.observe(graph, []).unwrap();
        assert!(session.check(graph, [0]).unwrap().is_clean());
    }
}
/// A lost part never gives an answer. Without the index everything goes on.
#[test]
fn a_damaged_index_refuses_and_can_be_given_up() {
    let mut store = Store::new();
    let tip = small(&mut store);
    let whole = compact(&store, &[tip], 9).unwrap();
    let index = index_of(&mut store, tip);
    let kept = DeclaredIndex::open(&store, index)
        .unwrap()
        .extract()
        .unwrap();
    let graph = Graph::open(&store, tip).unwrap();
    let mut good = Session::new(Desk::default(), &graph, with(None, Evaluation::Eager)).unwrap();
    good.observe(&graph, [(1, 4)]).unwrap();
    let ids: BTreeSet<Id> = (1..=5).collect();
    let mut refused = 0;
    // One flipped bit in any byte of any body.
    let directory = 32 + 48 * u64::from_le_bytes(kept.bytes()[8..16].try_into().unwrap());
    for at in directory as usize..kept.bytes().len() {
        let mut bytes = kept.bytes().to_vec();
        bytes[at] ^= 1;
        let mut store = Store::new();
        store
            .attach(whole.bytes().to_vec(), whole.pin(), Verify::Now)
            .unwrap();
        if store.attach(bytes, kept.pin(), Verify::OnRead).is_err() {
            // Padding has to be zero.
            continue;
        }
        let graph = Graph::open(&store, tip).unwrap();
        let options = with(Some(index), Evaluation::Eager);
        let mut session = Session::new(Desk::default(), &graph, options).unwrap();
        let observed = session.observe(&graph, [(1, 4)]).map(|_| ());
        // Nobody has read the list of delays yet, since the root names the longest.
        if observed.is_err() {
            refused += 1;
            assert_eq!(observed, Err(Refusal::Graph(Error::Damaged)));
            assert_eq!(session.ticks(), 0);
            session.forget_index(&graph).unwrap();
            session.observe(&graph, [(1, 4)]).unwrap();
        }
        assert_eq!(seen(&session, &ids), seen(&good, &ids));
    }
    assert!(refused > 100, "{refused}");
}
/// Whatever an edit changed was asked about then, and not again.
#[test]
fn giving_up_an_index_asks_only_about_what_is_not_known() {
    let mut store = Store::new();
    let tip = small(&mut store);
    let index = index_of(&mut store, tip);
    let next = build(&mut store, &[tip], &[put(5, [2, 0], 0, false)]);
    let graph = Graph::open(&store, tip).unwrap();
    let after = Graph::open(&store, next).unwrap();
    let ops = Desk::default();
    let options = with(Some(index), Evaluation::Eager);
    let mut session = Session::new(ops.clone(), &graph, options).unwrap();
    session.revise(&after).unwrap();
    let before = ops.asked();
    session.forget_index(&after).unwrap();
    assert_eq!((session.is_indexed(), ops.asked() - before), (false, 4));
    session.observe(&after, []).unwrap();
    assert!(session.check(&after, [0]).unwrap().is_clean());
}
/// Opening reads the root of the index, whatever the graph holds.
#[test]
fn opening_a_large_session_asks_nobody() {
    let mut store = Store::new();
    let body = |id: Id| Body::new("Plain", 1, &[("watches", Value::Uint(id % 6))]).unwrap();
    let nodes = (1..=5_000).map(|id| Edit::PutNode(id, body(id)));
    let rows = (2..=5_000).map(|id| Edit::SetRow(id, vec![wire(id, id - 1, 1, false)]));
    let edits: Vec<Edit> = nodes.chain(rows).collect();
    let tip = build(&mut store, &[], &edits);
    let index = index_of(&mut store, tip);
    let graph = Graph::open(&store, tip).unwrap();
    let file = Directory::new();
    let options = with(Some(index), Evaluation::OnDemand);
    let mut session = Session::new(Desk::default(), &graph, options.clone()).unwrap();
    session.observe(&graph, []).unwrap();
    session.observe(&graph, []).unwrap();
    file.archive().save("main", &store, &mut session).unwrap();
    let ops = Desk::default();
    let found = file.archive().resume("main", ops.clone(), &store, options);
    let mut session = found.unwrap().unwrap();
    assert_eq!((ops.asked(), session.spent().physical.reads), (0, 0));
    session.demand(&graph, 1, [5_000]).unwrap();
    // Itself and what it read one tick before.
    assert_eq!(ops.asked(), 2);
}
