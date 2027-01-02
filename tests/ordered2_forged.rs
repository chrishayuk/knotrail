//! Commits made by hand, to mislead whoever reads them next to honest ones.
#![cfg(feature = "ordered2")]
#[cfg(feature = "query")]
use knotrail::Limits;
use knotrail::{
    ordered2::{
        audit, commit, compact, Body, EdgeDecl, Edit, Graph, Store, Value, Verify, Visited,
    },
    pin, Error, Pin,
};

const NODES: u64 = 2000;
/// Bytes before the entries of a segment, and in each entry.
const HEAD: usize = 32;
const ENTRY: usize = 48;

/// The bytes of an object in a segment.
fn object(segment: &[u8], wanted: &Pin) -> Vec<u8> {
    let word = |at: usize| u64::from_le_bytes(segment[at..at + 8].try_into().unwrap()) as usize;
    let mut entries = (0..word(8)).map(|i| HEAD + ENTRY * i);
    let entry = entries
        .find(|at| segment[*at..at + 32] == wanted[..])
        .unwrap();
    let start = word(entry + 32);
    segment[start..start + word(entry + 40)].to_vec()
}
/// A segment of any objects.
fn seal(objects: &[Vec<u8>]) -> (Pin, Vec<u8>) {
    let mut end = HEAD + ENTRY * objects.len();
    let mut entries = vec![];
    for bytes in objects {
        entries.push((pin(bytes), end as u64, bytes.len() as u64));
        end += bytes.len().next_multiple_of(8);
    }
    entries.sort();
    let mut out = b"KTSEG003".to_vec();
    for word in [entries.len() as u64, end as u64, 0] {
        out.extend(word.to_le_bytes());
    }
    for (pin, start, len) in entries {
        out.extend(pin);
        out.extend(start.to_le_bytes());
        out.extend(len.to_le_bytes());
    }
    let id = pin(&out);
    for bytes in objects {
        out.extend(bytes);
        out.resize(out.len().next_multiple_of(8), 0);
    }
    (id, out)
}
/// The root of an empty map.
fn empty(map: u8, words: usize) -> Vec<u8> {
    let head = [b"KTR2T", &[map, 0, 1][..], &[0; 8]].concat();
    [head, vec![0; 8 * words]].concat()
}
/// A chunk above the leaves with one link, which counts any number of entries.
fn above(leaf: &Pin, last: u64, entries: u64) -> Vec<u8> {
    let head = [b"KTR2T", &[b'N', 1, 1][..], &1u32.to_le_bytes(), &[0; 4]].concat();
    [
        head,
        last.to_le_bytes().to_vec(),
        leaf.to_vec(),
        entries.to_le_bytes().to_vec(),
    ]
    .concat()
}
/// No changes, as a commit lists them.
fn unchanged() -> Vec<u8> {
    [&b"KTR2X\0\0\0"[..], &0u64.to_le_bytes()].concat()
}
/// A commit without parents, with its objects apart from what `changes` and the
/// map of nodes refer to. Its own pin comes first.
fn forge(nodes: Vec<u8>, changes: Pin) -> (Pin, Vec<Vec<u8>>) {
    let maps = [nodes, empty(b'F', 2), empty(b'R', 3), empty(b'E', 1)];
    let mut state = b"KTR2S\0\0\0".to_vec();
    maps.iter().for_each(|root| state.extend(pin(root)));
    let head = [&b"KTR2C\0\0\0"[..], &0u64.to_le_bytes()].concat();
    let header = [head, pin(&state).to_vec(), changes.to_vec()].concat();
    let mut objects = maps.to_vec();
    objects.extend([state, header.clone()]);
    (pin(&header), objects)
}
/// Both rows are right, but the list of readers is that of another graph.
#[cfg(feature = "query")]
#[test]
fn readers_that_the_rows_do_not_have_are_refused() {
    let mut store = Store::new();
    let body = || Body::new("Op", 1, &[]).unwrap();
    let mut states = vec![];
    for (edge, target) in [(1, 2), (2, 2), (1, 3)] {
        let weight = 1.0;
        let edge = EdgeDecl {
            id: edge,
            target,
            port: 0,
            weight,
            body: body(),
        };
        let mut edits: Vec<_> = (1..=3).map(|id| Edit::PutNode(id, body())).collect();
        edits.push(Edit::SetRow(1, vec![edge]));
        let made = commit(&store, &[], &edits).unwrap();
        let tip = made.admit(&mut store).unwrap();
        let alone = compact(&store, &[tip], 1).unwrap();
        let state: Pin = object(alone.bytes(), &tip)[16..48].try_into().unwrap();
        states.push(object(alone.bytes(), &state));
    }
    // The third of four roots, behind a head of eight bytes.
    let readers = 8 + 2 * 32..8 + 3 * 32;
    let ask = |store: &Store<'_>, tip| {
        let query = knotrail::cypher::parse("MATCH (a {id:2})<-[:Op]-(b) RETURN b.id").unwrap();
        let graph = Graph::open(store, tip).unwrap();
        let limits = Limits {
            visits: 10,
            reads: 10,
        };
        query.run(&graph, limits).map(|answer| answer.visits)
    };
    for (other, expected) in [
        (0, Ok(2)),
        // Another use of the same owner, and none at all.
        (1, Err(Error::Invalid.into())),
        (2, Ok(1)),
    ] {
        let mut state = states[0].clone();
        state[readers.clone()].copy_from_slice(&states[other][readers.clone()]);
        let head = [&b"KTR2C\0\0\0"[..], &0u64.to_le_bytes()].concat();
        let header = [head, pin(&state).to_vec(), pin(&unchanged()).to_vec()].concat();
        let (id, bytes) = seal(&[state, header.clone(), unchanged()]);
        store.attach(bytes, id, Verify::Now).unwrap();
        assert_eq!(ask(&store, pin(&header)), expected);
        assert_eq!(audit(&store, pin(&header)).is_ok(), other == 0);
    }
}
/// The nodes of one graph with the rows of another, which has one more occurrence.
#[test]
fn a_visit_refuses_a_row_of_nobody() {
    for extra in [1, 2, 4] {
        let (mut store, mut states) = (Store::new(), vec![]);
        for has_extra in [false, true] {
            let ids = (1..=4).filter(|id| has_extra || *id != extra);
            let mut edits: Vec<_> = ids
                .map(|id| Edit::PutNode(id, Body::new("Op", 1, &[]).unwrap()))
                .collect();
            if has_extra {
                let edge = EdgeDecl {
                    id: 1,
                    target: 3,
                    port: 0,
                    weight: 1.0,
                    body: Body::new("Op", 1, &[]).unwrap(),
                };
                edits.push(Edit::SetRow(extra, vec![edge]));
            }
            let made = commit(&store, &[], &edits).unwrap();
            let tip = made.admit(&mut store).unwrap();
            let alone = compact(&store, &[tip], 1).unwrap();
            let state: Pin = object(alone.bytes(), &tip)[16..48].try_into().unwrap();
            states.push(object(alone.bytes(), &state));
        }
        // The second of four roots, behind a head of eight bytes.
        let rows = 8 + 32..8 + 2 * 32;
        let mut state = states[0].clone();
        state[rows.clone()].copy_from_slice(&states[1][rows]);
        let head = [&b"KTR2C\0\0\0"[..], &0u64.to_le_bytes()].concat();
        let header = [head, pin(&state).to_vec(), pin(&unchanged()).to_vec()].concat();
        let (id, bytes) = seal(&[state, header.clone(), unchanged()]);
        store.attach(bytes, id, Verify::Now).unwrap();
        let graph = Graph::open(&store, pin(&header)).unwrap();
        let all = |_: Visited<'_>| Ok::<_, Error>(());
        assert_eq!(
            graph.visit(0..=u64::MAX, all),
            Err(Error::Invalid),
            "{extra}"
        );
        assert!(audit(&store, pin(&header)).is_err());
    }
}
/// Both orders of the two commits, because each is walked in the order of pins.
fn beside(make: impl Fn(Pin, u64) -> (Pin, Vec<Vec<u8>>)) {
    let mut store = Store::new();
    let body = |n| Body::new("Op", 1, &[("v", Value::Int(n))]).unwrap();
    let edits: Vec<_> = (1..=NODES)
        .map(|n| Edit::PutNode(n, body(n as i64)))
        .collect();
    let honest = commit(&store, &[], &edits).unwrap();
    let honest = honest.admit(&mut store).unwrap();
    let alone = compact(&store, &[honest], 10).unwrap();
    let state: Pin = object(alone.bytes(), &honest)[16..48].try_into().unwrap();
    let root: Pin = object(alone.bytes(), &state)[8..40].try_into().unwrap();
    // Something is below it, or nothing could be left out.
    assert!(object(alone.bytes(), &root)[6] > 0);
    for first in [true, false] {
        let mut forged = (1..).map(|n| make(root, n));
        let (evil, objects) = forged.find(|(id, _)| (*id < honest) == first).unwrap();
        let (id, bytes) = seal(&objects);
        store.attach(bytes, id, Verify::Now).unwrap();
        assert!(Graph::open(&store, evil).is_ok());
        assert!(audit(&store, evil).is_err());
        let packed = compact(&store, &[honest, evil], 10).unwrap();
        let mut copy = Store::new();
        copy.attach(packed.bytes().to_vec(), packed.pin(), Verify::Now)
            .unwrap();
        audit(&copy, honest).unwrap();
        let graph = Graph::open(&copy, honest).unwrap();
        for n in 1..=NODES {
            assert_eq!(
                graph.get(n).unwrap().record.get("v").unwrap(),
                Value::Int(n as i64)
            );
        }
    }
}
/// It says that the upper part of an honest map is a leaf of its own.
#[test]
fn a_forged_leaf_costs_others_nothing_in_a_compaction() {
    beside(|root, n| {
        let (id, mut objects) = forge(above(&root, NODES, n), pin(&unchanged()));
        objects.push(unchanged());
        (id, objects)
    });
}
/// It says that the upper part of an honest map is its list of changes.
#[test]
fn forged_changes_cost_others_nothing_in_a_compaction() {
    beside(|root, n| {
        let leaf = empty(b'N', 1);
        let (id, mut objects) = forge(above(&pin(&leaf), n, n), root);
        objects.push(leaf);
        (id, objects)
    });
}
