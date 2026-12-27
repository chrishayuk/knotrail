#![cfg(all(feature = "ordered2", feature = "snapshot"))]
//! Graphs that come from `ordered1` and go back to it.
#[path = "random/xorshift.rs"]
mod random;

use knotrail::{ordered2::*, snapshot, visit};
use knotrail::{snapshot::Snapshot, Error, Pin};
use random::Random;

impl Random {
    fn next(&mut self, n: u64) -> u64 {
        self.draw() % n
    }
}
/// Sparse IDs, a shared hub and exact repeated connections.
fn old(n: u64, parent: Pin) -> Vec<u8> {
    let mut r = Random(n + 99);
    let id = |i: u64| 3 * i + 5;
    let wires: Vec<Vec<_>> = (0..n)
        .map(|i| {
            let far = id(r.next(n));
            let mut row = vec![id(0), far, far, id((i + 1) % n)];
            row.truncate(r.next(5) as usize);
            row.into_iter()
                .enumerate()
                .map(|(k, target)| snapshot::Edge {
                    target,
                    port: k as u32 % 2,
                    role: "FEEDS",
                    weight: if k == 1 { -0.0 } else { 0.1 * i as f64 },
                    origin: i + 1,
                })
                .collect()
        })
        .collect();
    let rows: Vec<_> = wires
        .iter()
        .enumerate()
        .map(|(i, e)| {
            let node = snapshot::Node {
                id: id(i as u64),
                label: "Op",
                value: -(i as i64),
                origin: 7,
            };
            (node, e.as_slice())
        })
        .collect();
    snapshot::encode(&rows, parent, 1 << 30).unwrap()
}
type Path = (u64, u64, usize, Option<(u64, usize)>, u64);

#[test]
fn ordered1_import_preserves_walks_and_exports_identical_bytes() {
    for n in [1, 2, 40, 1000] {
        let bytes = old(n, [3; 32]);
        let source = Snapshot::identify(&bytes, 1 << 30).unwrap();
        let mut store = Store::new();
        let tip = import(&store, source).unwrap().admit(&mut store).unwrap();
        let g = Graph::open(&store, tip).unwrap();
        let (nodes, edges) = source.counts();
        assert_eq!(audit(&store, tip), Ok((nodes as u64, edges as u64)));
        let rows = g.rows().unwrap();
        for id in 0..3 * n + 9 {
            assert_eq!(rows.row(id), g.row(id));
        }
        assert_eq!(export(&g, [3; 32], 1 << 30).unwrap(), bytes);
        let starts: Vec<_> = source.nodes().map(|n| n.id).collect();
        let (mut a, mut b): (Vec<Path>, Vec<Path>) = (vec![], vec![]);
        visit(
            &starts,
            Some(0.3),
            |id| source.row(id),
            |u| u.edge.target,
            |s, x, y, w| {
                let y = y.map(|y| (y.edge.target, y.slot));
                a.push((s, x.edge.target, x.slot, y, w.to_bits()));
                Ok(())
            },
        )
        .unwrap();
        visit(
            &starts,
            Some(0.3),
            |id| g.row(id),
            |u| u.target,
            |s, x, y, w| {
                let y = y.map(|y| (y.target, y.slot));
                b.push((s, x.target, x.slot, y, w.to_bits()));
                Ok(())
            },
        )
        .unwrap();
        assert_eq!(a, b);
        for id in starts {
            let mut resolved: Vec<_> = g
                .incoming(id)
                .unwrap()
                .iter()
                .map(|i| g.edge(i.edge).unwrap())
                .map(|u| (u.owner, u.slot))
                .collect();
            resolved.sort();
            let want: Vec<_> = source
                .incoming(id)
                .unwrap()
                .map(|u| (u.source, u.slot))
                .collect();
            assert_eq!(resolved, want);
        }
        assert!(matches!(g.row(1), Err(Error::Missing)));
    }
}

#[test]
fn an_edit_shares_almost_everything_and_compaction_is_canonical() {
    let bytes = old(20_000, [0; 32]);
    let mut store = Store::new();
    let source = Snapshot::identify(&bytes, 1 << 30).unwrap();
    let first = import(&store, source).unwrap().admit(&mut store).unwrap();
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
    assert_eq!(
        export(&Graph::open(&copy, first).unwrap(), [0; 32], 1 << 30).unwrap(),
        bytes
    );
}
