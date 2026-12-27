#![cfg(feature = "compute")]
//! The indexes beside a graph: what they hold, that following an edit gives what
//! making them again gives, and that they are no part of any history.
mod indexed;

use indexed::*;
use knotrail::{
    compute::{DeclaredIndex, Index, Operations, OrderIndex, Refusal},
    ordered2::{audit, compact, verify_history, Edit, Graph, Store, Verify},
    Error, Id, Pin,
};
use std::collections::BTreeSet;

/// Everything that a declared index can be asked, from the consumer alone.
fn check_reads(ops: &Desk, graph: &Graph<'_>, index: &DeclaredIndex<'_>) {
    let nodes = graph.nodes().unwrap();
    let rows: Vec<_> = nodes.iter().map(|n| graph.row(n.id).unwrap()).collect();
    let delays: Vec<u64> = rows
        .iter()
        .map(|row| row.uses().iter().map(|u| ops.delay(u)).max().unwrap_or(0))
        .collect();
    let ids = |is_one: &dyn Fn(usize) -> bool| -> Vec<Id> {
        let found = (0..nodes.len()).filter(|i| is_one(*i));
        found.map(|i| nodes[i].id).collect()
    };
    assert_eq!(index.longest(), delays.iter().copied().max().unwrap_or(0));
    assert_eq!(index.readers().unwrap(), ids(&|i| delays[i] > 0));
    for n in 0..=TOPICS {
        let topic = topic(n);
        let had = ids(&|i| ops.topics(&nodes[i], rows[i].uses()).contains(&topic));
        assert_eq!(index.under(&topic).unwrap(), had);
        let watched = ids(&|i| ops.watches(&nodes[i]).contains(&topic));
        assert_eq!(index.watchers(&topic).unwrap(), watched);
    }
}
#[test]
fn following_edits_gives_the_index_that_making_it_again_gives() {
    let ops = Desk::default();
    let (mut declared, mut orders, mut cycles) = (0, 0, 0);
    for seed in 1..60 {
        let (mut random, mut store) = (Random(seed), Store::new());
        let mut tip = build(&mut store, &[], &first(&mut random));
        let graph = Graph::open(&store, tip).unwrap();
        let index = DeclaredIndex::build(&ops, &graph).unwrap();
        let order = OrderIndex::build(&ops, &graph).unwrap().unwrap();
        let mut index = index.admit(&mut store).unwrap();
        let mut order = Some(order.admit(&mut store).unwrap());
        for _ in 0..25 {
            let graph = Graph::open(&store, tip).unwrap();
            let mut edits = edits(&mut random, &graph, &BTreeSet::new());
            if random.draw() % 20 == 0 {
                edits.push(any_row(&mut random, 1));
            }
            let next = build(&mut store, &[tip], &edits);
            let before = Graph::open(&store, tip).unwrap();
            let after = Graph::open(&store, next).unwrap();
            let opened = DeclaredIndex::open(&store, index).unwrap();
            let followed = opened.follow(&ops, &before, &after).unwrap();
            let made = DeclaredIndex::build(&ops, &after).unwrap();
            assert_eq!(followed.pin(), made.pin());
            let ordered = match order {
                Some(order) => {
                    let opened = OrderIndex::open(&store, order).unwrap();
                    opened.follow(&ops, &before, &after).unwrap()
                }
                None => OrderIndex::build(&ops, &after).unwrap(),
            };
            let is_ordered = OrderIndex::build(&ops, &after).unwrap().is_some();
            assert_eq!(ordered.is_some(), is_ordered);
            cycles += usize::from(ordered.is_none());
            tip = next;
            declared += usize::from(followed.pin() != index);
            index = followed.admit(&mut store).unwrap();
            order = ordered.map(|new| new.admit(&mut store).unwrap());
            let graph = Graph::open(&store, tip).unwrap();
            let opened = DeclaredIndex::open(&store, index).unwrap();
            opened.audit(&ops, &graph).unwrap();
            check_reads(&ops, &graph, &opened);
            if let Some(order) = order {
                orders += 1;
                let opened = OrderIndex::open(&store, order).unwrap();
                opened.audit(&ops, &graph).unwrap();
            }
        }
    }
    assert!(
        declared > 500 && orders > 500 && cycles > 5,
        "{declared} {orders} {cycles}"
    );
}
/// A graph with both of its indexes.
fn indexed(store: &mut Store<'_>, seed: u64) -> (Pin, Pin, Pin) {
    let tip = build(store, &[], &first(&mut Random(seed)));
    let ops = Desk::default();
    let graph = Graph::open(store, tip).unwrap();
    let index = DeclaredIndex::build(&ops, &graph).unwrap();
    let order = OrderIndex::build(&ops, &graph).unwrap().unwrap();
    let index = index.admit(store).unwrap();
    (tip, index, order.admit(store).unwrap())
}
#[test]
fn an_index_is_no_history() {
    let mut store = Store::new();
    let tip = build(&mut store, &[], &first(&mut Random(1)));
    let plain = compact(&store, &[tip], 9).unwrap();
    let (same, index, order) = indexed(&mut store, 1);
    assert_eq!(same, tip);
    // An audit does not meet it, and compaction leaves it out.
    audit(&store, tip).unwrap();
    assert_eq!(verify_history(&store, tip, 9), Ok(1));
    let without = compact(&store, &[tip], 9).unwrap();
    assert_eq!(plain.bytes(), without.bytes());
    // It is no commit, no graph and not the other kind of index.
    for pin in [index, order] {
        assert_eq!(Graph::open(&store, pin).err(), Some(Error::Invalid));
        assert!(compact(&store, &[pin], 9).is_err());
    }
    assert_eq!(
        DeclaredIndex::open(&store, order).err(),
        Some(Error::Invalid)
    );
    assert_eq!(OrderIndex::open(&store, index).err(), Some(Error::Invalid));
    assert_eq!(DeclaredIndex::open(&store, tip).err(), Some(Error::Invalid));

    // Copied by itself, it works beside what compaction kept.
    let ops = Desk::default();
    let mut copy = Store::new();
    let declared = DeclaredIndex::open(&store, index)
        .unwrap()
        .extract()
        .unwrap();
    let ordered = OrderIndex::open(&store, order).unwrap().extract().unwrap();
    for segment in [&without, &declared, &ordered] {
        let bytes = segment.bytes().to_vec();
        copy.attach(bytes, segment.pin(), Verify::Now).unwrap();
    }
    let graph = Graph::open(&copy, tip).unwrap();
    let opened = DeclaredIndex::open(&copy, index).unwrap();
    opened.audit(&ops, &graph).unwrap();
    let opened = OrderIndex::open(&copy, order).unwrap();
    opened.audit(&ops, &graph).unwrap();
}
/// The bytes are part of a saved file, so a change of them has to be noticed.
#[test]
fn the_bytes_of_an_index_stay_the_same() {
    let mut store = Store::new();
    let (_, index, order) = indexed(&mut store, 1);
    let hex = |pin: Pin| pin.iter().map(|b| format!("{b:02x}")).collect::<String>();
    assert_eq!(
        [hex(index), hex(order)],
        [
            "e70229a8c1bd46abb9db35a6324b88eb9c93152dee4b6ce2a430431e5af07fae",
            "256e840533d727fbb40e51a36412e19671d2105cef70012e9291fb9743cd5730"
        ]
    );
}
#[test]
fn an_index_of_something_else_is_not_followed() {
    let mut store = Store::new();
    let (tip, index, order) = indexed(&mut store, 1);
    let next = build(&mut store, &[tip], &[put(1, [3, 0], 0, false)]);
    let before = Graph::open(&store, tip).unwrap();
    let after = Graph::open(&store, next).unwrap();
    let new = Desk {
        is_new: true,
        ..Desk::default()
    };
    let ops = Desk::default();
    let index = DeclaredIndex::open(&store, index).unwrap();
    let order = OrderIndex::open(&store, order).unwrap();
    let stale = || Refusal::Graph(Error::Stale);
    assert_eq!(index.follow(&new, &before, &after).unwrap_err(), stale());
    assert_eq!(index.follow(&ops, &after, &before).unwrap_err(), stale());
    assert_eq!(index.audit(&ops, &after), Err(stale()));
    assert_eq!(index.audit(&new, &before), Err(stale()));
    assert_eq!(order.follow(&new, &before, &after).unwrap_err(), stale());
    assert_eq!(order.audit(&ops, &after), Err(stale()));
}
/// The audit asks the consumer, so it finds what no session has run into yet.
#[test]
fn an_audit_finds_operations_that_changed_without_a_version() {
    let mut store = Store::new();
    let (tip, index, _) = indexed(&mut store, 1);
    let graph = Graph::open(&store, tip).unwrap();
    let index = DeclaredIndex::open(&store, index).unwrap();
    for slip in [Slip::Delay, Slip::Topics, Slip::Watches] {
        let ops = Desk {
            slip: Some(slip),
            ..Desk::default()
        };
        let found = index.audit(&ops, &graph);
        assert_eq!(found, Err(Refusal::Graph(Error::Invalid)), "{slip:?}");
    }
}
/// The longest delay can go with one edit, and the next one takes its place.
#[test]
fn the_longest_delay_falls_when_its_only_reader_goes() {
    let ops = Desk::default();
    let mut store = Store::new();
    let nodes = (1..=4).map(|id| put(id, [0, 0], 0, false));
    let reads = |id: Id, delay| Edit::SetRow(id, vec![wire(10 * id, 1, delay, false)]);
    let edits: Vec<_> = nodes.chain([reads(2, 9), reads(3, 4)]).collect();
    let mut tip = build(&mut store, &[], &edits);
    let graph = Graph::open(&store, tip).unwrap();
    let index = DeclaredIndex::build(&ops, &graph).unwrap();
    let mut index = index.admit(&mut store).unwrap();
    for (edit, longest) in [(reads(2, 1), 4), (reads(3, 0), 1), (reads(2, 0), 0)] {
        let next = build(&mut store, &[tip], &[edit]);
        let before = Graph::open(&store, tip).unwrap();
        let after = Graph::open(&store, next).unwrap();
        let opened = DeclaredIndex::open(&store, index).unwrap();
        let followed = opened.follow(&ops, &before, &after).unwrap();
        let made = DeclaredIndex::build(&ops, &after).unwrap();
        assert_eq!(followed.pin(), made.pin());
        index = followed.admit(&mut store).unwrap();
        tip = next;
        let opened = DeclaredIndex::open(&store, index).unwrap();
        assert_eq!(opened.longest(), longest);
    }
}
/// An edit of a large graph makes few new objects.
#[test]
fn following_an_edit_costs_what_was_edited() {
    let ops = Desk::default();
    let mut store = Store::new();
    let nodes = (1..=20_000).map(|id| put(id, [id % 7, 0], id % 5, false));
    let rows = (2..=20_000).map(|id| {
        let row = vec![wire(id, id - 1, id % 2, false)];
        Edit::SetRow(id, row)
    });
    let edits: Vec<_> = nodes.chain(rows).collect();
    let tip = build(&mut store, &[], &edits);
    let size = |index: &Index| index.segment().bytes().len();
    let graph = Graph::open(&store, tip).unwrap();
    let index = DeclaredIndex::build(&ops, &graph).unwrap();
    let order = OrderIndex::build(&ops, &graph).unwrap().unwrap();
    let whole = [size(&index), size(&order)];
    let index = index.admit(&mut store).unwrap();
    let order = order.admit(&mut store).unwrap();
    let edits = [put(9_000, [2, 6], 1, false)];
    let next = build(&mut store, &[tip], &edits);
    let before = Graph::open(&store, tip).unwrap();
    let after = Graph::open(&store, next).unwrap();
    let index = DeclaredIndex::open(&store, index).unwrap();
    let index = index.follow(&ops, &before, &after).unwrap();
    let order = OrderIndex::open(&store, order).unwrap();
    let order = order.follow(&ops, &before, &after).unwrap().unwrap();
    assert!(size(&index) * 50 < whole[0], "{} {whole:?}", size(&index));
    // Only the root names another state.
    assert!(size(&order) < 300, "{}", size(&order));
}
