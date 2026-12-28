#![cfg(feature = "ordered2")]
//! A complete graph that is loaded reads back as it was declared.
#[path = "random/xorshift.rs"]
mod random;

use knotrail::{ordered2::*, visit, Error, Id, Pin};
use random::Random;

/// What the commits name as the source of their graph.
const SOURCE: Pin = [3; 32];
/// The factor of a second hop.
const SECOND: f64 = 0.3;

impl Random {
    fn next(&mut self, n: u64) -> u64 {
        self.draw() % n
    }
}
fn id(i: u64) -> Id {
    3 * i + 5
}
/// Sparse IDs, a shared hub and exact repeated connections. Edge IDs count
/// from one in the order of owners and slots.
fn declared(n: u64) -> Vec<Declared> {
    let mut r = Random(n + 99);
    let mut last = 0;
    (0..n)
        .map(|i| {
            let far = id(r.next(n));
            let mut row = vec![id(0), far, far, id((i + 1) % n)];
            row.truncate(r.next(5) as usize);
            let uses = row.into_iter().enumerate().map(|(k, target)| {
                last += 1;
                EdgeDecl {
                    id: last,
                    target,
                    port: k as u32 % 2,
                    weight: if k == 1 { -0.0 } else { 0.1 * i as f64 },
                    body: Body::new("FEEDS", i + 1, &[]).unwrap(),
                }
            });
            let value = [("value", Value::Int(-(i as i64)))];
            (id(i), Body::new("Op", 7, &value).unwrap(), uses.collect())
        })
        .collect()
}
fn loaded(rows: &[Declared]) -> (Store<'static>, Pin) {
    let mut store = Store::new();
    let first = load(&store, SOURCE, rows.iter().cloned().map(Ok)).unwrap();
    let tip = first.admit(&mut store).unwrap();
    (store, tip)
}
/// Every occurrence and every use of a graph are these, bit for bit.
fn assert_reads_as(graph: &Graph<'_>, rows: &[Declared]) {
    let nodes = graph.nodes().unwrap();
    assert_eq!(nodes.len(), rows.len());
    for (node, (id, body, uses)) in nodes.iter().zip(rows) {
        assert_eq!(node.id, *id);
        assert_eq!(node.record, body.record());
        let row = graph.row(*id).unwrap();
        assert_eq!(row.uses().len(), uses.len());
        for (slot, (stored, given)) in row.uses().iter().zip(uses).enumerate() {
            assert_eq!((stored.owner, stored.slot), (*id, slot));
            assert_eq!(stored.declaration(), *given);
            assert_eq!(stored.weight.to_bits(), given.weight.to_bits());
        }
    }
}
/// A row as the walk takes it: target and slot of each use, and its weight.
type Hops = Vec<((Id, usize), f64)>;
/// Start, first target and slot, second target and slot, bits of the weight.
type Path = (Id, Id, usize, Option<(Id, usize)>, u64);

#[test]
fn a_loaded_graph_reads_and_walks_as_it_was_declared() {
    for n in [1, 2, 40, 1000] {
        let rows = declared(n);
        let (store, tip) = loaded(&rows);
        let g = Graph::open(&store, tip).unwrap();
        let uses: usize = rows.iter().map(|(_, _, uses)| uses.len()).sum();
        assert_eq!(g.counts(), Ok((n, uses as u64)));
        assert_eq!(audit(&store, tip), Ok((n, uses as u64)));
        // History checks cannot replay a loaded graph, and say that they did not.
        assert_eq!(verify_history(&store, tip, 1), Ok(1));
        assert!(g.parents().unwrap().is_empty());
        assert_reads_as(&g, &rows);
        let all = g.rows().unwrap();
        for id in 0..3 * n + 9 {
            assert_eq!(all.row(id), g.row(id));
        }
        let starts: Vec<Id> = rows.iter().map(|(id, _, _)| *id).collect();
        // The same walk over the rows as they were declared.
        let plain = |id: Id| -> Result<Hops, Error> {
            let at = starts.binary_search(&id).map_err(|_| Error::Missing)?;
            let hop = |(slot, edge): (usize, &EdgeDecl)| ((edge.target, slot), edge.weight);
            Ok(rows[at].2.iter().enumerate().map(hop).collect())
        };
        let (mut a, mut b): (Vec<Path>, Vec<Path>) = (vec![], vec![]);
        visit(
            &starts,
            Some(SECOND),
            plain,
            |(target, _)| target,
            |s, x, y, w| {
                a.push((s, x.0, x.1, y, w.to_bits()));
                Ok(())
            },
        )
        .unwrap();
        visit(
            &starts,
            Some(SECOND),
            |id| g.row(id),
            |u| u.target,
            |s, x, y, w| {
                let y = y.map(|y| (y.target, y.slot));
                b.push((s, x.target, x.slot, y, w.to_bits()));
                Ok(())
            },
        )
        .unwrap();
        assert!(a.len() >= uses);
        assert_eq!(a, b);
        for id in starts.iter().copied() {
            let mut resolved: Vec<_> = g
                .incoming(id)
                .unwrap()
                .iter()
                .map(|i| g.edge(i.edge).unwrap())
                .map(|u| (u.owner, u.slot))
                .collect();
            resolved.sort();
            let readers = |(owner, _, uses): &Declared| {
                let (owner, uses) = (*owner, uses.clone());
                let slots = uses.into_iter().enumerate();
                slots.filter_map(move |(slot, u)| (u.target == id).then_some((owner, slot)))
            };
            let want: Vec<_> = rows.iter().flat_map(readers).collect();
            assert_eq!(resolved, want);
        }
        assert!(matches!(g.row(1), Err(Error::Missing)));
    }
}
/// Rows have to come in ascending order, and a use needs its target.
#[test]
fn a_graph_that_is_not_complete_or_not_in_order_is_refused() {
    let rows = declared(40);
    let load_all = |rows: Vec<Declared>| load(&Store::new(), SOURCE, rows.into_iter().map(Ok));
    let mut turned = rows.clone();
    turned.swap(3, 4);
    assert!(load_all(turned).is_err());
    let mut twice = rows.clone();
    twice.insert(3, rows[3].clone());
    assert!(load_all(twice).is_err());
    let failing = rows.iter().cloned().map(Ok).chain([Err(Error::Stale)]);
    assert_eq!(
        load(&Store::new(), SOURCE, failing).err(),
        Some(Error::Stale)
    );
    assert!(load_all(rows).is_ok());
}
#[test]
fn a_missing_target_and_a_repeated_edge_id_are_refused() {
    let load_all =
        |rows: Vec<Declared>| load(&Store::new(), SOURCE, rows.into_iter().map(Ok)).err();
    let rows = declared(40);
    let at = rows.iter().position(|r| r.2.len() > 1).unwrap();
    let mut gone = rows.clone();
    gone[at].2[0].target = 1;
    assert_eq!(load_all(gone), Some(Error::Invalid));
    let mut twice = rows.clone();
    twice[at].2[1].id = twice[at].2[0].id;
    assert_eq!(load_all(twice), Some(Error::Invalid));
}
#[test]
fn an_edit_shares_almost_everything_and_compaction_is_canonical() {
    let rows = declared(20_000);
    let (mut store, first) = loaded(&rows);
    let whole = store.size().1;
    let mut e = Graph::open(&store, first)
        .unwrap()
        .edge(9_000)
        .unwrap()
        .declaration();
    e.target = 5;
    let c = commit(&store, &[first], &[Edit::ReplaceEdge(e)]).unwrap();
    assert!(c.segment().bytes().len() * 25 < whole);
    let tip = c.admit(&mut store).unwrap();
    // An unrelated branch must not affect a compaction that leaves it out.
    let spare = commit(&store, &[first], &[Edit::RemoveEdge(1)])
        .unwrap()
        .admit(&mut store)
        .unwrap();
    let packed = compact(&store, &[tip], 9).unwrap();
    let mut copy = Store::new();
    copy.attach(packed.bytes(), packed.pin(), Verify::Now)
        .unwrap();
    assert_eq!(compact(&copy, &[tip], 9).unwrap(), packed);
    assert_eq!(verify_history(&copy, tip, 9), Ok(2));
    assert!(Graph::open(&copy, spare).is_err());
    assert_reads_as(&Graph::open(&copy, first).unwrap(), &rows);
}
