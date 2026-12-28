#![cfg(all(feature = "compute", feature = "sqlite"))]
//! A resumed session puts everything in doubt without a list. It never differs
//! from one that has each place in its list of doubts.
mod indexed;
#[path = "saved/shelf.rs"]
mod shelf;

use indexed::*;
use knotrail::{
    compute::{Codec, DeclaredIndex, Evaluation, Options, Refusal, Session, Unindexed},
    ordered2::{compact, Edit, Graph, Store, Verify},
    Id, Pin,
};
use shelf::Shelf;
use std::{collections::BTreeSet, env, fs, process};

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
type Held = (Option<u64>, Option<Pin>, Option<Pin>);
/// What a session holds now, with nothing asked for.
fn seen(session: &Session<Desk>, ids: &BTreeSet<Id>) -> Vec<Held> {
    let places = (0..session.ticks()).flat_map(|tick| ids.iter().map(move |id| (tick, *id)));
    let look = |(tick, id)| {
        let value = session.value(tick, id).copied();
        (value, session.cause(tick, id), session.provenance(tick, id))
    };
    places.map(look).collect()
}
type Call<'c> = dyn Fn(&mut Session<Desk>) -> Result<(), Refusal<()>> + 'c;

#[test]
fn doubt_without_a_list_never_differs_from_a_list() {
    let (mut steps, mut refused) = (0, 0);
    for seed in 1..150 {
        let (mut random, mut store) = (Random(seed), Store::new());
        let evaluation = match seed % 4 {
            0 => Evaluation::Eager,
            _ => Evaluation::OnDemand,
        };
        let mut tip = build(&mut store, &[], &first(&mut random));
        let index = {
            let graph = Graph::open(&store, tip).unwrap();
            DeclaredIndex::build(&Desk::default(), &graph).unwrap()
        };
        let index = index.admit(&mut store).unwrap();
        let options = Options {
            index: (seed % 3 > 0).then_some(index),
            needs_index: seed % 3 > 0,
            evaluation,
            ..LIMITS
        };
        let graph = Graph::open(&store, tip).unwrap();
        let ids_of = |graph: &Graph<'_>| -> Vec<Id> {
            graph.nodes().unwrap().iter().map(|node| node.id).collect()
        };
        let mut ever: BTreeSet<Id> = ids_of(&graph).into_iter().collect();
        let eager = Options {
            evaluation: Evaluation::Eager,
            ..options.clone()
        };
        let mut listed = Session::new(Desk::default(), &graph, eager).unwrap();
        let mut given = BTreeSet::new();
        for _ in 0..1 + seed % 4 {
            let ids = ids_of(&graph);
            let id = ids[random.draw() as usize % ids.len()];
            given.insert(id);
            listed.observe(&graph, [(id, random.draw() % 9)]).unwrap();
        }
        let file = env::temp_dir().join(format!("knotrail-lazy-{}-{seed}", process::id()));
        // Without a single saved result, opening leaves everything in doubt.
        let archive = Shelf::open(&file, Numbers, 0);
        archive.save("main", &store, &mut listed).unwrap();
        let found = archive.resume("main", Desk::default(), &store, options);
        let mut lazy = found.unwrap().unwrap();
        // This puts every place in doubt by itself. Both are told to, because having
        // again what was given up is logical work, and having what was lost is not.
        for session in [&mut listed, &mut lazy] {
            session.release(&graph, session.ticks()).unwrap();
        }
        listed.change_options(|options| options.evaluation = evaluation);
        for _ in 0..14 {
            let ids = ids_of(&Graph::open(&store, tip).unwrap());
            let id = ids[random.draw() as usize % ids.len()];
            let tick = random.draw() % listed.ticks();
            let value = Some(random.draw() % 9).filter(|value| *value > 2);
            let kind = random.draw() % 12;
            let next = match kind {
                3..=5 => {
                    let graph = Graph::open(&store, tip).unwrap();
                    let edits: Vec<Edit> = edits(&mut random, &graph, &given);
                    build(&mut store, &[tip], &edits)
                }
                _ => tip,
            };
            let graph = Graph::open(&store, tip).unwrap();
            let after = Graph::open(&store, next).unwrap();
            ever.extend(ids_of(&after));
            let mut both = |run: &Call| {
                let (one, other) = (run(&mut listed), run(&mut lazy));
                assert_eq!(one, other, "{seed} {kind}");
                let (one_spent, other_spent) = (listed.spent(), lazy.spent());
                assert_eq!(one_spent.logical, other_spent.logical, "{seed} {kind}");
                assert_eq!(one_spent.invalidated, other_spent.invalidated);
                refused += usize::from(one.is_err());
            };
            match kind {
                0..=2 => {
                    given.insert(id);
                    both(&|s| s.observe(&graph, [(id, 3)]).map(|_| ()));
                }
                3 => both(&|s| s.probe(|probe| probe.revise(&after).map(|_| ()))),
                4 | 5 => {
                    let from = match kind {
                        4 => 0,
                        _ => tick,
                    };
                    both(&|s| s.revise_from(&after, from, None).map(|_| ()));
                    if lazy.revision() == next {
                        tip = next;
                    }
                }
                6 => {
                    given.insert(id);
                    both(&|s| s.intervene(&graph, tick, id, value).map(|_| ()));
                }
                7 => both(&|s| s.withdraw(&graph, tick, id).map(|_| ())),
                8 | 9 => both(&|s| s.demand(&graph, tick, [id]).map(|_| ())),
                10 if random.draw() % 4 == 0 => both(&|s| s.settle(&graph).map(|_| ())),
                _ => both(&|s| {
                    s.check(&graph, [tick])
                        .map(|found| assert!(found.mismatches.is_empty()))
                }),
            }
            assert_eq!(seen(&listed, &ever), seen(&lazy, &ever), "{seed} {kind}");
            steps += 1;
        }
        let graph = Graph::open(&store, tip).unwrap();
        for session in [&mut listed, &mut lazy] {
            session.settle(&graph).unwrap();
        }
        assert_eq!(seen(&listed, &ever), seen(&lazy, &ever), "{seed}");
        drop(lazy);
        drop(archive);
        for end in ["", "-wal", "-shm", "-journal"] {
            let mut name = file.clone().into_os_string();
            name.push(end);
            _ = fs::remove_file(name);
        }
    }
    assert!(steps > 2000 && refused > 20, "{steps} {refused}");
}
/// Whatever was given up is logical work again, also if it was lost before, and
/// what is only lost is none.
#[test]
fn a_release_after_opening_costs_what_it_costs_without_a_stop() {
    let mut paid = 0;
    for (seed, is_indexed) in (1..10).flat_map(|seed| [(seed, false), (seed, true)]) {
        let (mut random, mut store) = (Random(seed), Store::new());
        let tip = build(&mut store, &[], &first(&mut random));
        let index = {
            let graph = Graph::open(&store, tip).unwrap();
            DeclaredIndex::build(&Desk::default(), &graph).unwrap()
        };
        let index = index.admit(&mut store).unwrap();
        let options = Options {
            index: is_indexed.then_some(index),
            ..LIMITS
        };
        let graph = Graph::open(&store, tip).unwrap();
        let ids: Vec<Id> = graph.nodes().unwrap().iter().map(|node| node.id).collect();
        const TICKS: u64 = 4;
        let values: Vec<_> = (0..TICKS)
            .map(|_| (ids[random.draw() as usize % ids.len()], random.draw() % 9))
            .collect();
        let file = env::temp_dir().join(format!(
            "knotrail-given-up-{}-{seed}-{is_indexed}",
            process::id()
        ));
        fs::create_dir(&file).unwrap();
        for before in 0..=TICKS {
            let mut one = Session::new(Desk::default(), &graph, options.clone()).unwrap();
            for value in &values {
                one.observe(&graph, [*value]).unwrap();
            }
            let archive = Shelf::open(&file.join(format!("{before}")), Numbers, 0);
            archive.save("main", &store, &mut one).unwrap();
            let found = archive.resume("main", Desk::default(), &store, options.clone());
            let mut other = found.unwrap().unwrap();
            for session in [&mut one, &mut other] {
                session.release(&graph, before).unwrap();
            }
            for (tick, id) in (0..TICKS).flat_map(|t| ids.iter().map(move |id| (t, *id))) {
                let done = [&mut one, &mut other].map(|s| {
                    let done = s.demand(&graph, tick, [id]).map(|_| ());
                    (done, s.spent().logical, s.value(tick, id).copied())
                });
                let at = format!("{seed} {is_indexed} {before}: {id} at {tick}");
                assert_eq!(done[0], done[1], "{at}");
                paid += done[0].1.operations;
                assert!(tick < before || done[0].1.operations == 0, "{at}");
            }
        }
        fs::remove_dir_all(&file).unwrap();
    }
    assert!(paid > 100, "{paid}");
}
/// Who cannot afford to ask about everything is told why it would come to that.
#[test]
fn opening_without_the_index_that_it_needs_is_refused() {
    let mut store = Store::new();
    let edits = [put(1, [0, 0], 0, false), put(2, [1, 0], 0, false)];
    let tip = build(&mut store, &[], &edits);
    let ops = Desk::default();
    let index = DeclaredIndex::build(&ops, &Graph::open(&store, tip).unwrap()).unwrap();
    let next = build(&mut store, &[tip], &[put(1, [2, 0], 0, false)]);
    let whole = compact(&store, &[tip, next], 9).unwrap();
    let mut damaged = index.segment().bytes().to_vec();
    // The first byte of each body, so that of the root too.
    let directory = 32 + 48 * u64::from_le_bytes(damaged[8..16].try_into().unwrap()) as usize;
    for at in (directory..damaged.len()).step_by(8) {
        damaged[at] ^= 1;
    }
    let mut other = Store::new();
    other
        .attach(whole.bytes().to_vec(), whole.pin(), Verify::Now)
        .unwrap();
    let segment = index.segment().pin();
    other.attach(damaged, segment, Verify::OnRead).unwrap();
    let pin = index.admit(&mut store).unwrap();
    let new = Desk {
        is_new: true,
        ..Desk::default()
    };
    let cases = [
        (&store, tip, &ops, Some(pin), None),
        (&store, tip, &ops, None, Some(Unindexed::Unnamed)),
        (&store, tip, &ops, Some([9; 32]), Some(Unindexed::Lost)),
        (&store, tip, &ops, Some(tip), Some(Unindexed::Damaged)),
        (&other, tip, &ops, Some(pin), Some(Unindexed::Damaged)),
        (&store, next, &ops, Some(pin), Some(Unindexed::OtherGraph)),
        (&store, tip, &new, Some(pin), Some(Unindexed::OtherVersion)),
    ];
    for (store, commit, ops, index, refusal) in cases {
        let graph = Graph::open(store, commit).unwrap();
        for needs_index in [true, false] {
            let options = Options {
                index,
                needs_index,
                ..LIMITS
            };
            let before = ops.asked();
            let opened = Session::new(ops.clone(), &graph, options);
            match refusal.filter(|_| needs_index) {
                Some(why) => {
                    assert_eq!(opened.err(), Some(Refusal::Unindexed(why)));
                    assert_eq!(ops.asked(), before);
                }
                None => assert_eq!(opened.unwrap().is_indexed(), refusal.is_none()),
            }
        }
    }
}
