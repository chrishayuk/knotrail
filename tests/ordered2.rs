#![cfg(feature = "ordered2")]
//! Compare the experimental profile with `ordered1` and a plain model.
#[path = "random/xorshift.rs"]
mod random;

use knotrail::{ordered2::*, snapshot, visit};
use knotrail::{snapshot::Snapshot, Error, Pin};
use random::Random;
use std::collections::BTreeMap;

impl Random {
    fn next(&mut self, n: u64) -> u64 {
        self.draw() % n
    }
}
fn body(label: &str) -> Body {
    Body::new(label, 1, &[]).unwrap()
}
fn edge(id: u64, target: u64) -> EdgeDecl {
    EdgeDecl {
        id,
        target,
        port: 0,
        weight: 0.5,
        body: body("FEEDS"),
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

/// Random edits against a plain map. Every state must match the model, the
/// audit reconstruction, and a graph built in one step without the history.
#[test]
fn edited_state_equals_the_same_graph_built_fresh() {
    let mut r = Random(42);
    let mut store = Store::new();
    let mut model: BTreeMap<u64, Vec<EdgeDecl>> = BTreeMap::new();
    let mut tip: Option<Pin> = None;
    let mut next = 1;
    for step in 0..160 {
        let mut edits = vec![];
        let grow = step % 40 < 25;
        for _ in 0..=r.next(40) {
            let ids: Vec<_> = model.keys().copied().collect();
            let pick = |r: &mut Random| ids[r.next(ids.len() as u64) as usize];
            match r.next(if grow { 6 } else { 9 }) {
                0..=1 => {
                    let id = 1 + r.next(1 << 40);
                    model.entry(id).or_default();
                    edits.push(Edit::PutNode(id, body("Op")));
                }
                2..=4 if !ids.is_empty() => {
                    // Prefer one hub so that a reverse row spans many chunks.
                    let target = if r.next(2) == 0 { ids[0] } else { pick(&mut r) };
                    let owner = pick(&mut r);
                    let row = model.get_mut(&owner).unwrap();
                    let slot = r.next(row.len() as u64 + 1) as usize;
                    row.insert(slot, edge(next, target));
                    edits.push(Edit::InsertEdge(owner, slot, edge(next, target)));
                    next += 1;
                }
                5..=6 if !ids.is_empty() => {
                    let (owner, target) = (pick(&mut r), pick(&mut r));
                    if let Some(e) = model.get_mut(&owner).unwrap().first_mut() {
                        e.target = target;
                        edits.push(Edit::ReplaceEdge(e.clone()));
                    }
                }
                7 if !ids.is_empty() => {
                    let row = model.get_mut(&pick(&mut r)).unwrap();
                    if !row.is_empty() {
                        edits.push(Edit::RemoveEdge(row.remove(0).id));
                    }
                }
                8 if !ids.is_empty() => {
                    let id = pick(&mut r);
                    for (owner, row) in &mut model {
                        if *owner == id || row.iter().any(|e| e.target == id) {
                            row.retain(|e| *owner != id && e.target != id);
                            edits.push(Edit::SetRow(*owner, row.clone()));
                        }
                    }
                    model.remove(&id);
                    edits.push(Edit::RemoveNode(id));
                }
                _ => {}
            }
        }
        let parents: Vec<_> = tip.into_iter().collect();
        let pin = commit(&store, &parents, &edits)
            .unwrap()
            .admit(&mut store)
            .unwrap();
        tip = Some(pin);
        audit(&store, pin).unwrap();
        let mut fresh: Vec<_> = model
            .keys()
            .map(|n| Edit::PutNode(*n, body("Op")))
            .collect();
        fresh.extend(model.iter().map(|(n, row)| Edit::SetRow(*n, row.clone())));
        let mut other = Store::new();
        let direct = commit(&other, &[], &fresh)
            .unwrap()
            .admit(&mut other)
            .unwrap();
        let (a, b) = (
            Graph::open(&store, pin).unwrap(),
            Graph::open(&other, direct).unwrap(),
        );
        assert_eq!(a.state(), b.state());
        assert_ne!(a.commit(), b.commit());
        for (id, row) in &model {
            let got: Vec<_> = a
                .row(*id)
                .unwrap()
                .uses()
                .iter()
                .map(|u| u.declaration())
                .collect();
            assert_eq!(&got, row);
        }
    }
    assert!(model.len() > 50 && next > 500);
    assert_eq!(verify_history(&store, tip.unwrap(), 160), Ok(160));
    assert_eq!(verify_history(&store, tip.unwrap(), 159), Err(Error::Limit));
}

fn small(store: &mut Store<'_>) -> Pin {
    let mut edits: Vec<_> = (1..=6).map(|i| Edit::PutNode(i, body("Op"))).collect();
    edits.push(Edit::SetRow(1, vec![edge(10, 4), edge(11, 4), edge(12, 5)]));
    edits.push(Edit::SetRow(2, vec![edge(20, 5)]));
    commit(store, &[], &edits).unwrap().admit(store).unwrap()
}
/// Any change to these bytes must be deliberate and noted in the design.
#[test]
fn stored_identities_are_pinned() {
    let hex = |p: Pin| p.iter().map(|b| format!("{b:02x}")).collect::<String>();
    let mut store = Store::new();
    let named = Body::new("Op", 1, &[("name", Value::Text("x"))]).unwrap();
    let mut edits: Vec<_> = (1..=200).map(|i| Edit::PutNode(i, named.clone())).collect();
    edits.extend((2..=200).map(|i| Edit::SetRow(i, vec![edge(2 * i, 1), edge(2 * i + 1, i - 1)])));
    let first = commit(&store, &[], &edits)
        .unwrap()
        .admit(&mut store)
        .unwrap();
    let edits = [
        Edit::ReplaceEdge(edge(9, 1)),
        Edit::InsertEdge(1, 0, edge(1000, 7)),
        Edit::RemoveEdge(12),
        Edit::RemoveNode(200),
        Edit::SetRow(200, vec![]),
    ];
    let tip = commit(&store, &[first], &edits)
        .unwrap()
        .admit(&mut store)
        .unwrap();
    let state = Graph::open(&store, tip).unwrap().state();
    assert_eq!(
        hex(state),
        "0cf49dd6831c7ae6e65bdb871a0c9255bd1927af636a51cffe751eb1a7e62c2c"
    );
    assert_eq!(
        hex(tip),
        "589e0c28dbd28fd5d6c08b59127e1ec7c6eb944d4652ca00ff577c2c598756af"
    );
    assert_eq!(
        hex(compact(&store, &[tip], 9).unwrap().pin()),
        "88dabc0dd0fd41e0c7bca3c4c18bf3ec73c6f3a7169a13c6f432054dbb662545"
    );
}
#[test]
fn identical_uses_keep_separate_identities_across_moves() {
    let mut store = Store::new();
    let base = small(&mut store);
    let edits = [
        Edit::InsertEdge(1, 0, edge(13, 6)),
        Edit::ReplaceEdge(edge(11, 5)),
    ];
    let next = commit(&store, &[base], &edits)
        .unwrap()
        .admit(&mut store)
        .unwrap();
    let (a, b) = (
        Graph::open(&store, base).unwrap(),
        Graph::open(&store, next).unwrap(),
    );
    assert_eq!(
        (a.edge(11).unwrap().slot, a.edge(11).unwrap().target),
        (1, 4)
    );
    assert_eq!(
        (b.edge(11).unwrap().slot, b.edge(11).unwrap().target),
        (2, 5)
    );
    // The equal sibling moved with the insertion and kept its own target.
    assert_eq!(
        (b.edge(10).unwrap().slot, b.edge(10).unwrap().target),
        (1, 4)
    );
    let d = diff(&a, &b).unwrap();
    assert!(d.nodes.is_empty());
    let ids: Vec<_> = d.edges.iter().map(|e| e.id).collect();
    assert_eq!(ids, [10, 11, 12, 13]);
    assert!(d.edges[3].before.is_none());
}
#[test]
fn equal_state_does_not_merge_histories() {
    let mut store = Store::new();
    let base = small(&mut store);
    let there = commit(&store, &[base], &[Edit::ReplaceEdge(edge(20, 6))])
        .unwrap()
        .admit(&mut store)
        .unwrap();
    let back = commit(&store, &[there], &[Edit::ReplaceEdge(edge(20, 5))])
        .unwrap()
        .admit(&mut store)
        .unwrap();
    let (a, b) = (
        Graph::open(&store, base).unwrap(),
        Graph::open(&store, back).unwrap(),
    );
    assert_eq!(a.state(), b.state());
    assert_ne!(a.commit(), b.commit());
    assert_eq!(b.parents().unwrap(), [there]);
}
#[test]
fn refused_edits_name_the_reason_and_prepare_nothing() {
    let mut store = Store::new();
    let base = small(&mut store);
    let size = store.size();
    let nan = EdgeDecl {
        weight: f64::NAN,
        ..edge(30, 4)
    };
    for (edits, error) in [
        (vec![Edit::RemoveNode(4)], Error::Missing),
        (vec![Edit::RemoveNode(1)], Error::Missing),
        (vec![Edit::RemoveNode(9)], Error::Missing),
        (vec![Edit::RemoveEdge(9)], Error::Missing),
        (vec![Edit::InsertEdge(1, 0, edge(30, 9))], Error::Missing),
        (vec![Edit::InsertEdge(9, 0, edge(30, 1))], Error::Missing),
        (vec![Edit::InsertEdge(1, 4, edge(30, 4))], Error::Invalid),
        (vec![Edit::InsertEdge(1, 0, edge(20, 4))], Error::Invalid),
        (vec![Edit::InsertEdge(1, 0, edge(10, 4))], Error::Invalid),
        (vec![Edit::InsertEdge(1, 0, nan)], Error::Invalid),
        (vec![Edit::PutNode(0, body("Op"))], Error::Invalid),
    ] {
        assert_eq!(
            commit(&store, &[base], &edits).unwrap_err(),
            error,
            "{edits:?}"
        );
    }
    // What a commit records is read again by others, so an edit has to be valid
    // even if a later one takes it back.
    let nan = EdgeDecl {
        weight: f64::NAN,
        ..edge(30, 4)
    };
    for (owner, edge) in [(0, edge(30, 4)), (1, edge(0, 4)), (1, nan)] {
        let id = edge.id;
        let edits = [Edit::InsertEdge(owner, 0, edge), Edit::RemoveEdge(id)];
        let refused = commit(&store, &[base], &edits).unwrap_err();
        assert_eq!(refused, Error::Invalid, "{edits:?}");
    }
    assert_eq!(commit(&store, &[[1; 32]], &[]).unwrap_err(), Error::Missing);
    assert_eq!(
        commit(&store, &[base, base], &[]).unwrap_err(),
        Error::Invalid
    );
    assert_eq!(store.size(), size);
    // Removing the consumer and its inputs together is a valid final state.
    let edits = [
        Edit::RemoveNode(1),
        Edit::RemoveNode(4),
        Edit::SetRow(1, vec![]),
    ];
    let next = commit(&store, &[base], &edits)
        .unwrap()
        .admit(&mut store)
        .unwrap();
    assert_eq!(audit(&store, next), Ok((4, 1)));
}
#[test]
fn merges_keep_both_parents_and_refuse_overlap() {
    let mut store = Store::new();
    let base = small(&mut store);
    let mut on = |parent: Pin, edits: &[Edit]| {
        commit(&store, &[parent], edits)
            .unwrap()
            .admit(&mut store)
            .unwrap()
    };
    let a = on(base, &[Edit::ReplaceEdge(edge(10, 6))]);
    let b = on(
        base,
        &[Edit::ReplaceEdge(edge(20, 6)), Edit::PutNode(7, body("Op"))],
    );
    let c = on(base, &[Edit::RemoveEdge(12)]);
    let d = on(base, &[Edit::RemoveNode(6)]);
    let same = on(
        base,
        &[Edit::PutNode(3, body("Op")), Edit::ReplaceEdge(edge(10, 6))],
    );
    let clash = on(base, &[Edit::InsertEdge(2, 0, edge(40, 1))]);
    let twin = on(base, &[Edit::InsertEdge(3, 0, edge(40, 1))]);
    let conflicts = |x, y| match merge(&store, x, y, 99).unwrap() {
        Merged::Conflicts(c) => c,
        Merged::Clean(_) => vec![],
    };
    // A mistake of the caller, not a place where both sides differ.
    assert_eq!(merge(&store, a, a, 99).unwrap_err(), Error::Invalid);
    assert_eq!(conflicts(a, c), [Conflict::Row(1)]);
    // Valid alone, but one side removed what the other started to use.
    assert_eq!(conflicts(a, d), [Conflict::Combined(Error::Missing)]);
    // Independent publishers chose the same new edge ID.
    assert_eq!(conflicts(clash, twin), [Conflict::Combined(Error::Invalid)]);
    let join = |store: &mut Store, x, y| match merge(store, x, y, 99).unwrap() {
        Merged::Clean(c) => c.admit(store).unwrap(),
        Merged::Conflicts(c) => panic!("{c:?}"),
    };
    let ab = join(&mut store, a, b);
    let ba = join(&mut store, b, a);
    let same = join(&mut store, a, same);
    let view = |p| Graph::open(&store, p).unwrap();
    assert_eq!(view(ab).parents().unwrap(), [a, b]);
    assert_eq!(view(ab).state(), view(ba).state());
    assert_ne!(ab, ba);
    assert_eq!(view(same).state(), view(a).state());
    assert_eq!(view(ab).edge(10).unwrap().target, 6);
    assert_eq!(view(ab).edge(20).unwrap().target, 6);
    assert!(view(ab).get(7).is_ok());
    assert_eq!(verify_history(&store, ab, 9), Ok(4));
    // Two best bases. Refuse instead of choosing one.
    assert_eq!(merge(&store, ab, ba, 99).unwrap_err(), Error::Unsupported);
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
#[test]
fn every_changed_byte_is_refused_before_or_during_use() {
    let mut store = Store::new();
    let tip = small(&mut store);
    let good = compact(&store, &[tip], 9).unwrap();
    let mut first = Store::new();
    first
        .attach(good.bytes(), good.pin(), Verify::OnRead)
        .unwrap();
    assert_eq!(audit(&first, tip), Ok((6, 4)));
    for i in 0..good.bytes().len() {
        let mut bad = good.bytes().to_vec();
        bad[i] ^= 1;
        let mut s = Store::new();
        assert!(s.attach(bad.as_slice(), good.pin(), Verify::Now).is_err());
        assert_eq!(s.size(), (0, 0));
        // Lazy admission finds the same damage once the object is read.
        if s.attach(bad.as_slice(), good.pin(), Verify::OnRead).is_ok() {
            assert!(verify_history(&s, tip, 9).is_err() || compact(&s, &[tip], 9).is_err());
        }
        assert!(s
            .attach(&good.bytes()[..i], good.pin(), Verify::Now)
            .is_err());
    }
}
/// A mounted segment skips the directory check, so damage must be caught by
/// the reads that depend on it. No damaged byte may change an answer.
#[test]
fn mounted_segments_refuse_damage_and_never_substitute() {
    let mut store = Store::new();
    let tip = small(&mut store);
    let good = compact(&store, &[tip], 9).unwrap().bytes().to_vec();
    let read = |bytes: &[u8]| -> Result<_, Error> {
        let mut store = Store::new();
        store.mount(bytes)?;
        let g = Graph::open(&store, tip)?;
        let rows = g.nodes()?.into_iter().map(|n| g.row(n.id).map(|_| n.id));
        let rows = rows.collect::<Result<Vec<_>, _>>()?;
        // History is included so that every stored object is read.
        Ok((g.state(), rows, verify_history(&store, tip, 9)?))
    };
    let expected = read(&good).unwrap();
    let mut refused = 0;
    for at in 0..good.len() {
        let mut bad = good.clone();
        bad[at] ^= 1;
        match read(&bad) {
            Ok(answer) => assert_eq!(answer, expected),
            Err(_) => refused += 1,
        }
        if at % 7 == 0 {
            assert!(read(&good[..at]).is_err());
        }
    }
    // Only alignment padding may pass unnoticed.
    assert!(refused * 10 > good.len() * 9, "{refused} of {}", good.len());
}
#[test]
fn typed_properties_are_canonical_and_block_a_lossy_export() {
    let pin = [9; 32];
    let all = [
        ("z", Value::Float(-0.0)),
        ("a", Value::Bool(true)),
        ("b", Value::Int(-1)),
        ("c", Value::Uint(u64::MAX)),
        ("d", Value::Text("é")),
        ("e", Value::Bytes(&[0, 255])),
        ("f", Value::Resource(pin, 1 << 40)),
    ];
    let mut reversed = all;
    reversed.reverse();
    let b = Body::new("Tensor", 3, &all).unwrap();
    assert_eq!(b, Body::new("Tensor", 3, &reversed).unwrap());
    assert_ne!(b, Body::new("Tensor", 3, &all[1..]).unwrap());
    assert_eq!(b.record().get("f"), Some(Value::Resource(pin, 1 << 40)));
    let Some(Value::Float(z)) = b.record().get("z") else {
        panic!()
    };
    assert!(z == 0.0 && z.is_sign_negative());
    for bad in [
        &[("a", Value::Int(1)), ("a", Value::Int(2))][..],
        &[("no space", Value::Int(1))],
        &[("a", Value::Float(f64::INFINITY))],
    ] {
        assert_eq!(Body::new("Tensor", 3, bad), Err(Error::Invalid));
    }
    let huge = vec![0; 70_000];
    assert_eq!(
        Body::new("T", 3, &[("a", Value::Bytes(&huge))]),
        Err(Error::Limit)
    );
    let mut store = Store::new();
    let tip = commit(&store, &[], &[Edit::PutNode(1, b)])
        .unwrap()
        .admit(&mut store)
        .unwrap();
    let g = Graph::open(&store, tip).unwrap();
    assert_eq!(export(&g, [0; 32], 1 << 20), Err(Error::Unsupported));
}
#[cfg(feature = "sqlite")]
#[test]
fn branches_publish_atomically_and_refuse_stale_writers() {
    let dir = std::env::temp_dir().join(format!("knotrail-ordered2-{}", std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    let file = dir.join("graph");
    let mut repo = Repository::create(&file, Durability::Device).unwrap();
    let mut store = Store::new();
    let first = commit(&store, &[], &[Edit::PutNode(1, body("Op"))]).unwrap();
    assert!(repo.branch("main", "none").is_err());
    let base = repo.publish("main", &first, &[]).unwrap();
    assert!(repo.publish("main", &first, &[]).is_err());
    first.admit(&mut store).unwrap();
    assert_eq!(repo.branch("experiment", "main").unwrap(), base);
    assert!(repo.branch("experiment", "main").is_err());
    let edit = |id| commit(&store, &[base], &[Edit::PutNode(id, body("Op"))]).unwrap();
    let (a, b, late) = (edit(2), edit(3), edit(4));
    repo.publish("main", &a, &[]).unwrap();
    repo.publish("experiment", &b, &[]).unwrap();
    assert!(repo.publish("main", &late, &[]).is_err());
    drop(repo);
    let repo = Repository::open(&file, Durability::Device).unwrap();
    assert_eq!(
        repo.branches().unwrap(),
        [("experiment".into(), b.pin()), ("main".into(), a.pin())]
    );
    for verify in [Verify::Now, Verify::OnRead] {
        let s = repo.load(verify).unwrap();
        assert_eq!(verify_history(&s, a.pin(), 9), Ok(2));
        let Merged::Clean(m) = merge(&s, a.pin(), b.pin(), 9).unwrap() else {
            panic!()
        };
        assert_eq!(m.parents(), [a.pin(), b.pin()]);
        // The refused publication left no objects behind.
        assert!(Graph::open(&s, late.pin()).is_err());
    }
    drop(repo);
    std::fs::remove_dir_all(dir).unwrap();
}
/// The slots run against the ids of the uses, so no other order passes for it.
#[test]
fn readers_come_by_owner_and_then_by_use() {
    const HUB: u64 = 1;
    const ELSEWHERE: u64 = 2;
    const OWNERS: u64 = 150;
    let mut r = Random(7);
    let mut ids: Vec<u64> = (1..=4 * OWNERS).collect();
    for i in (1..ids.len()).rev() {
        ids.swap(i, r.next(i as u64 + 1) as usize);
    }
    let owners = (0..OWNERS).map(|i| OWNERS + 9 - i);
    let mut wanted: Vec<(u64, u64)> = vec![];
    let mut edits = vec![Edit::PutNode(HUB, body("Hub"))];
    edits.push(Edit::PutNode(ELSEWHERE, body("Op")));
    for (owner, uses) in owners.zip(ids.chunks_mut(4)) {
        uses.sort_by(|a, b| b.cmp(a));
        wanted.extend(uses.iter().map(|id| (owner, *id)));
        edits.push(Edit::PutNode(owner, body("Op")));
        let row = uses.iter().map(|id| edge(*id, HUB)).collect();
        edits.push(Edit::SetRow(owner, row));
    }
    wanted.sort();
    let mut store = Store::new();
    let all = commit(&store, &[], &edits).unwrap();
    let all = all.admit(&mut store).unwrap();
    let away: Vec<_> = (1..=OWNERS).map(|id| edge(id, ELSEWHERE)).collect();
    let away: Vec<_> = away.into_iter().map(Edit::ReplaceEdge).collect();
    let fewer = commit(&store, &[all], &away).unwrap();
    let fewer = fewer.admit(&mut store).unwrap();

    let readers = |commit, of| -> Vec<(u64, u64)> {
        let readers = Graph::open(&store, commit).unwrap().incoming(of).unwrap();
        readers.iter().map(|i| (i.owner, i.edge)).collect()
    };
    assert_eq!(readers(all, HUB), wanted);
    let (gone, left): (Vec<_>, Vec<_>) = wanted.iter().partition(|(_, id)| *id <= OWNERS);
    assert_eq!(readers(fewer, HUB), left);
    assert_eq!(readers(fewer, ELSEWHERE), gone);
}
