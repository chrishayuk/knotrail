use super::{
    entry::{delay_key, topic_key, Side, DELAYS, LONG, TOPICS},
    *,
};
use crate::{
    compute::{
        meter::Meter,
        order::{self, Heights, Order},
        reach::between,
        rows::Rows,
        Call, Dependence, Operations, Topic,
    },
    ordered2::{commit, tree::Changes, Body, EdgeDecl, Edit, Graph, Occurrence, Outgoing},
    Id,
};
use std::{cell::Cell, collections::BTreeMap, convert::Infallible, time::Instant};

const YESTERDAY: &str = "YESTERDAY";
const HISTORY: &str = "HISTORY";
/// Only who reads what matters here.
struct Uses;
impl Operations for Uses {
    type Value = ();
    type Error = Infallible;
    fn version(&self) -> Pin {
        [1; 32]
    }
    fn run(&self, _: Call<'_, ()>) -> Result<(), Infallible> {
        Ok(())
    }
    fn identity(&self, (): &()) -> Pin {
        [0; 32]
    }
    fn delay(&self, edge: &Outgoing<'_>) -> u64 {
        (edge.record.label == YESTERDAY).into()
    }
    fn dependence(&self, edge: &Outgoing<'_>, target: &Occurrence<'_>) -> Dependence {
        match edge.record.label == HISTORY || target.record.origin == 2 {
            true => Dependence::History,
            false => Dependence::Value,
        }
    }
    /// Those of a higher origin share a topic by tens.
    fn topics(&self, node: &Occurrence<'_>, _: &[Outgoing<'_>]) -> Vec<Topic> {
        let has_topic = node.record.origin == 3;
        has_topic.then(|| tens(node.id / 100)).into_iter().collect()
    }
}
fn tens(n: u64) -> Topic {
    Topic::new("tens", &n.to_le_bytes())
}
struct Random(u64);
impl Random {
    fn below(&mut self, n: u64) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (self.0 >> 33) % n
    }
}
fn node(id: Id, origin: u64) -> Edit {
    Edit::PutNode(id, Body::new("Op", origin, &[]).unwrap())
}
fn wire(id: Id, target: Id, label: &str) -> EdgeDecl {
    EdgeDecl {
        id,
        target,
        port: 0,
        weight: 1.0,
        body: Body::new(label, 1, &[]).unwrap(),
    }
}
fn build(store: &mut Store<'_>, parents: &[Pin], edits: &[Edit]) -> Pin {
    commit(store, parents, edits).unwrap().admit(store).unwrap()
}

/// Topics that differ in a late word alone lie next to each other.
#[test]
fn a_map_of_long_keys_is_the_same_however_it_was_made() {
    let mut random = Random(1);
    let mut store = Store::new();
    let mut plain: BTreeMap<Key<LONG>, Vec<u8>> = BTreeMap::new();
    let mut stage = Stage::new(&store);
    let mut root = MapBuilder::new(TOPICS).finish(&mut stage).unwrap();
    let (first, _) = stage.seal();
    store.admit(first).unwrap();
    for round in 0..200 {
        let mut changes = Changes::new();
        for _ in 0..random.below(60) {
            let mut key = [0; LONG];
            key[3] = random.below(3);
            key[4] = random.below(2);
            key[5] = random.below(if round % 2 == 0 { 40 } else { 4000 });
            let new = (random.below(3) > 0).then(|| vec![7; random.below(3) as usize]);
            if new.is_some() || plain.contains_key(&key) {
                changes.insert(key, new.map(Into::into));
            }
        }
        for (key, new) in &changes {
            match new {
                Some(value) => _ = plain.insert(*key, value.to_vec()),
                None => _ = plain.remove(key),
            }
        }
        let mut stage = Stage::new(&store);
        root = tree::update(&mut stage, &store, TOPICS, &root, changes).unwrap();
        let mut again = MapBuilder::new(TOPICS);
        let mut digests = crate::ordered2::store::Digests;
        for (key, value) in &plain {
            again.push(&mut digests, *key, value).unwrap();
        }
        assert_eq!(again.finish(&mut digests).unwrap(), root);
        let (segment, _) = stage.seal();
        store.admit(segment).unwrap();
        let mut listed = vec![];
        tree::scan(&store, TOPICS, &root, &[0; LONG], |key, value| {
            listed.push((key, value.to_vec()));
            Ok(true)
        })
        .unwrap();
        assert!(listed.into_iter().eq(plain.clone()));
        for (key, value) in &plain {
            let found = tree::get(&store, TOPICS, &root, key).unwrap();
            assert_eq!(found, Some(&value[..]));
        }
    }
    // Long and short keys are different layouts, whatever the letter.
    let short = Shape {
        tag: TOPICS.tag,
        width: 1,
    };
    let read = tree::get(&store, short, &root, &[0; 3]);
    assert_eq!(read, Err(Error::Unsupported));
}
/// Edits change the index as they change what a session holds in memory.
#[test]
fn an_order_index_follows_edits_as_memory_does() {
    const NODES: u64 = 30;
    let (mut rose, mut cycles) = (0, 0);
    for seed in 0..150 {
        let (mut random, mut store) = (Random(seed), Store::new());
        let nodes: Vec<Edit> = (1..=NODES).map(|id| node(id, 1)).collect();
        let mut tip = build(&mut store, &[], &nodes);
        let graph = Graph::open(&store, tip).unwrap();
        let mut memory = Order::of(&Uses, &Meter::default(), &graph)
            .unwrap()
            .unwrap();
        let index = OrderIndex::build(&Uses, &graph).unwrap().unwrap();
        let mut index = index.admit(&mut store).unwrap();
        for _ in 0..40 {
            let id = random.below(NODES) + 1;
            let mut edits = vec![node(id, random.below(9).max(1))];
            if random.below(4) > 0 {
                let labels = ["READS", "READS", "READS", HISTORY, YESTERDAY];
                let uses = (0..random.below(3)).map(|slot| {
                    let label = labels[random.below(5) as usize];
                    wire(10 * id + slot, random.below(NODES) + 1, label)
                });
                let targets: Vec<EdgeDecl> = uses.collect();
                edits.extend(targets.iter().map(|edge| node(edge.target, 1)));
                edits.push(Edit::SetRow(id, targets));
            } else if random.below(2) > 0 {
                let graph = Graph::open(&store, tip).unwrap();
                let is_there = graph.get(id).is_ok();
                if is_there && graph.incoming(id).unwrap().is_empty() {
                    edits = vec![Edit::SetRow(id, vec![]), Edit::RemoveNode(id)];
                }
            }
            let next = build(&mut store, &[tip], &edits);
            let before = Graph::open(&store, tip).unwrap();
            let after = Graph::open(&store, next).unwrap();
            let meter = Meter::default();
            let difference = between::<Infallible>(&meter, &before, &after).unwrap();
            let plan = order::follow(
                &memory,
                &Uses,
                &meter,
                &before,
                &after,
                &difference,
                &Rows::default(),
            )
            .unwrap();
            let opened = OrderIndex::open(&store, index).unwrap();
            let followed = opened.follow(&Uses, &before, &after).unwrap();
            assert_eq!(plan.is_some(), followed.is_some());
            let Some((plan, followed)) = plan.zip(followed) else {
                // Go on without this edit.
                cycles += 1;
                continue;
            };
            for (id, height) in plan.heights {
                rose += 1;
                memory.set(id, Some(height));
            }
            for id in &difference.removed {
                memory.set(*id, None);
                memory.set_heard(*id, false);
            }
            for id in &plan.heard {
                memory.set_heard(*id, true);
            }
            index = followed.admit(&mut store).unwrap();
            tip = next;
            let opened = OrderIndex::open(&store, index).unwrap();
            let graph = Graph::open(&store, tip).unwrap();
            opened.audit(&Uses, &graph).unwrap();
            for (id, height, is_heard) in memory.iter() {
                assert_eq!(opened.at(id).unwrap(), Some((height, is_heard)));
            }
            assert_eq!(opened.highest(), memory.highest());
        }
    }
    assert!(rose > 1000 && cycles > 100, "{rose} {cycles}");
}
/// Digests are right in all of these. Only the audit can refuse them.
#[test]
fn an_audit_refuses_a_resealed_order_that_is_wrong() {
    let mut store = Store::new();
    let edits = [
        node(1, 1),
        node(2, 1),
        node(3, 1),
        Edit::SetRow(2, vec![wire(20, 1, "READS")]),
        Edit::SetRow(3, vec![wire(30, 2, HISTORY)]),
    ];
    let tip = build(&mut store, &[], &edits);
    let graph = Graph::open(&store, tip).unwrap();
    // Height and need of 1, 2 and 3, the highest, and whether it is right.
    let right = (vec![(1, 0, true), (2, 1, true), (3, 2, false)], 2, true);
    let cases = [
        right,
        (vec![(1, 3, true), (2, 7, true), (3, 9, true)], 9, true),
        (vec![(1, 1, true), (2, 1, true), (3, 2, false)], 2, false),
        (vec![(1, 0, true), (2, 1, false), (3, 2, false)], 2, false),
        (vec![(1, 0, false), (2, 1, true), (3, 2, false)], 2, false),
        (vec![(1, 0, true), (2, 1, true), (3, 2, false)], 1, false),
        (vec![(1, 0, true), (2, 1, true)], 2, false),
        (
            vec![(1, 0, true), (2, 1, true), (3, 2, false), (4, 0, false)],
            2,
            false,
        ),
    ];
    for (entries, most, is_right) in cases {
        let mut copy = Store::new();
        let whole = crate::ordered2::compact(&store, &[tip], 9).unwrap();
        copy.admit(whole).unwrap();
        let mut stage = Stage::new(&copy);
        let mut map = MapBuilder::new(heights::HEIGHTS);
        for (id, height, is_heard) in &entries {
            let value = heights::encode(*height, *is_heard).unwrap();
            map.push(&mut stage, [*id, 0, 0], &value).unwrap();
        }
        let maps = [map.finish(&mut stage).unwrap()];
        let root = Root::new(Of::Order, graph.state(), Uses.version(), most, maps);
        let index = Index::seal(stage, &root).admit(&mut copy).unwrap();
        let graph = Graph::open(&copy, tip).unwrap();
        let audited = OrderIndex::open(&copy, index).unwrap().audit(&Uses, &graph);
        assert_eq!(audited.is_ok(), is_right, "{entries:?} {most}");
    }
}

/// Counts what is read, each time that it is.
struct Counting<'a> {
    store: &'a Store<'a>,
    objects: Cell<u64>,
    bytes: Cell<u64>,
}
impl Stored for Counting<'_> {
    fn find(&self, id: &Pin) -> Result<Option<&[u8]>, Error> {
        let found = self.store.find(id)?;
        let bytes = found.map_or(0, <[u8]>::len);
        self.objects.set(self.objects.get() + 1);
        self.bytes.set(self.bytes.get() + bytes as u64);
        Ok(found)
    }
}
fn counted(store: &Store<'_>, run: impl FnOnce(&Counting<'_>)) -> String {
    let counting = Counting {
        store,
        objects: Cell::new(0),
        bytes: Cell::new(0),
    };
    run(&counting);
    format!(
        "{} bytes in {} objects",
        counting.bytes.get(),
        counting.objects.get()
    )
}
fn size(index: &Index) -> String {
    let bytes = index.segment.bytes();
    let objects = u64::from_le_bytes(bytes[8..16].try_into().unwrap());
    format!("{} bytes in {objects} objects", bytes.len())
}
/// The figures in docs/performance.md:
/// cargo test --release -p knotrail --all-features --lib measure_indexes -- --ignored --nocapture
#[test]
#[ignore = "measures"]
fn measure_indexes() {
    for nodes in [10_000u64, 100_000, 1_000_000] {
        for (name, every, origin) in [
            ("nobody", u64::MAX, 1),
            ("ten", nodes / 10, 1),
            ("one in ten", 10, 1),
            ("everybody", 1, 1),
            ("everybody, and one in ten has a topic", 1, 3),
        ] {
            let mut random = Random(1);
            let mut store = Store::new();
            let mut edits = vec![];
            for id in 1..=nodes {
                edits.push(node(id, if id % 10 == 0 { origin } else { 1 }));
                let label = if id % every == 0 { YESTERDAY } else { "READS" };
                let target = random.below(id.max(2) - 1) + 1;
                let is_loop = label == "READS" && target == id;
                if !is_loop {
                    edits.push(Edit::SetRow(id, vec![wire(id, target, label)]));
                }
            }
            let tip = build(&mut store, &[], &edits);
            drop(edits);
            let (_, graph_bytes) = store.size();
            let before = Graph::open(&store, tip).unwrap();
            let clock = Instant::now();
            let declared = DeclaredIndex::build(&Uses, &before).unwrap();
            let made = clock.elapsed();
            let clock = Instant::now();
            let order = OrderIndex::build(&Uses, &before).unwrap().unwrap();
            println!("{nodes} occurrences, {name} read an earlier tick, graph {graph_bytes} bytes");
            println!("  declared: {}, made in {made:?}", size(&declared));
            println!("  order: {}, made in {:?}", size(&order), clock.elapsed());
            let declared = declared.admit(&mut store).unwrap();
            let order = order.admit(&mut store).unwrap();

            // One occurrence reads another one, and an earlier tick or not.
            let id = nodes / 2 + 1;
            let label = if id % every == 0 { "READS" } else { YESTERDAY };
            let edit = Edit::SetRow(id, vec![wire(id, 7, label)]);
            let next = build(&mut store, &[tip], &[edit]);
            let before = Graph::open(&store, tip).unwrap();
            let after = Graph::open(&store, next).unwrap();
            let opened = DeclaredIndex::open(&store, declared).unwrap();
            let clock = Instant::now();
            let followed = opened.follow(&Uses, &before, &after).unwrap();
            println!(
                "  declared, one edit: {} in {:?}",
                size(&followed),
                clock.elapsed()
            );
            let ordered = OrderIndex::open(&store, order).unwrap();
            let clock = Instant::now();
            let ordered = ordered.follow(&Uses, &before, &after).unwrap().unwrap();
            println!(
                "  order, one edit: {} in {:?}",
                size(&ordered),
                clock.elapsed()
            );

            let mut found = 0;
            let read = counted(&store, |store| {
                let root: Root<3> = Root::load(store, &declared, Of::Declared).unwrap();
                let from = delay_key(root.most, 0);
                tree::scan(store, DELAYS, &root.maps[2], &from, |_, _| {
                    found += 1;
                    Ok(found < 10)
                })
                .unwrap();
            });
            println!("  {found} readers found with {read}");
            if origin == 3 {
                let mut found = 0;
                let read = counted(&store, |store| {
                    let root: Root<3> = Root::load(store, &declared, Of::Declared).unwrap();
                    let from = topic_key(&tens(7), Side::Had, 0);
                    tree::scan(store, TOPICS, &root.maps[1], &from, |key, _| {
                        let is_there = key[..LONG - 1] == from[..LONG - 1];
                        found += u64::from(is_there);
                        Ok(is_there)
                    })
                    .unwrap();
                });
                println!("  {found} under one topic found with {read}");
            }
        }
    }
}
