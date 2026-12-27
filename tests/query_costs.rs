#![cfg(all(feature = "query", target_os = "macos"))]
//! Counts the instructions of queries on both formats, for docs/performance.md.
//! Run it by hand, in release mode.
use knotrail::{
    cypher::parse,
    ordered2::{import, Graph, Store, Verify},
    snapshot::{encode, Edge, Node, Snapshot},
    Found, Id, Limits, Pin, Projection,
};
use std::{hint::black_box, mem::zeroed};

/// Uses in the one long row, and readers of the one busy target.
const MANY: Id = 10_000;
const USES: Id = 3;
const STARTS: Id = 1_000;

/// Instructions that this process has retired.
fn instructions() -> u64 {
    // SAFETY: the structure is plain numbers, and its version is the one asked for.
    unsafe {
        let mut usage: libc::rusage_info_v4 = zeroed();
        let to = (&raw mut usage).cast();
        let failed = libc::proc_pid_rusage(libc::getpid(), libc::RUSAGE_INFO_V4, to);
        assert_eq!(failed, 0);
        usage.ri_instructions
    }
}
/// No limit on reads, because all of them are to be measured.
fn within(visits: usize) -> Limits {
    let reads = usize::MAX;
    Limits { visits, reads }
}
fn cost(work: impl FnOnce()) -> u64 {
    let before = instructions();
    work();
    instructions() - before
}
/// Every node has three scattered uses. Then come a node with a long row and one
/// that many read.
fn graph(nodes: Id) -> Vec<u8> {
    let (long, busy) = (nodes + 1, nodes + 2);
    let edge = |target| Edge {
        target,
        port: 0,
        role: "FEEDS",
        weight: 1.0,
        origin: 1,
    };
    let scattered = |n: Id| edge(1 + n.wrapping_mul(0x9e37_79b9_7f4a_7c15) % nodes);
    let row = |id: Id| -> Vec<_> {
        if id == long {
            return (1..=MANY).map(edge).collect();
        }
        let uses = if id == busy { 0 } else { USES };
        let mut row: Vec<_> = (0..uses).map(|slot| scattered(id * USES + slot)).collect();
        if (MANY..2 * MANY).contains(&id) {
            row.push(edge(busy));
        }
        row
    };
    let rows: Vec<_> = (1..=busy).map(row).collect();
    let node = |id| Node {
        id,
        label: "Op",
        value: 1,
        origin: 1,
    };
    let rows: Vec<_> = (1..)
        .map(node)
        .zip(rows.iter().map(|row| &row[..]))
        .collect();
    encode(&rows, Pin::default(), usize::MAX).unwrap()
}
/// One owner uses every other node once, and somebody asks who reads one of them.
/// That is two visits.
#[test]
#[ignore = "a measurement"]
fn worst() {
    const OWNER: Id = 1;
    const USES: Id = 1_000_000;
    let node = |id| Node {
        id,
        label: "Op",
        value: 1,
        origin: 1,
    };
    let edge = |target| Edge {
        target,
        port: 0,
        role: "FEEDS",
        weight: 1.0,
        origin: 1,
    };
    let row: Vec<_> = (0..USES).map(|n| edge(OWNER + 1 + n)).collect();
    let rows: Vec<_> = (OWNER..=OWNER + USES)
        .map(|id| (node(id), if id == OWNER { &row[..] } else { &[] }))
        .collect();
    let bytes = encode(&rows, Pin::default(), usize::MAX).unwrap();
    let old = Snapshot::identify(&bytes, usize::MAX).unwrap();
    let made = import(&Store::new(), old).unwrap();
    let segment = made.segment();
    let mut store = Store::new();
    store
        .attach(segment.bytes(), segment.pin(), Verify::Now)
        .unwrap();
    let graph = Graph::open(&store, made.pin()).unwrap();
    let plan = parse("MATCH (a {id:5})<-[:FEEDS]-(b) RETURN b.id").unwrap();
    let on_ordered1 = cost(|| assert_eq!(plan.inspect(old, 2).unwrap().visits, 2));
    let mut reads = 0;
    let on_ordered2 = cost(|| reads = plan.run(&graph, within(2)).unwrap().reads);
    assert_eq!(reads as Id, USES);
    println!("2 visits, {reads} reads: {on_ordered1} and {on_ordered2} instructions");
}
#[test]
#[ignore = "a measurement"]
fn costs() {
    for nodes in [100_000, 1_000_000] {
        let bytes = graph(nodes);
        let old = Snapshot::identify(&bytes, usize::MAX).unwrap();
        let mut first = Store::new();
        let made = import(&first, old).unwrap();
        let (segment, pin) = (made.segment().bytes().to_vec(), made.segment().pin());
        let tip = made.admit(&mut first).unwrap();
        drop(first);
        let (mut now, mut on_read) = (Store::new(), Store::new());
        let opened = [
            cost(|| _ = black_box(Snapshot::open(&bytes, old.root(), usize::MAX).unwrap())),
            cost(|| now.attach(&segment[..], pin, Verify::Now).unwrap()),
            cost(|| on_read.mount(&segment[..]).unwrap()),
        ];
        println!("{nodes} nodes, {} and {} bytes", bytes.len(), segment.len());
        println!("open: {opened:?}");
        let graphs = [&now, &on_read].map(|store| Graph::open(store, tip).unwrap());

        let (long, busy) = (nodes + 1, nodes + 2);
        // Far from the nodes that the long row and the busy node touch.
        let spread: Vec<Id> = (0..STARTS)
            .map(|n| 2 * MANY + n * (nodes - 2 * MANY) / STARTS)
            .collect();
        let by_id = |starts: &[Id], rest: &str| -> Vec<String> {
            let text = |id| format!("MATCH (a {{id:{id}}}){rest}(b) RETURN b.id");
            starts.iter().map(text).collect()
        };
        for (name, texts) in [
            ("forward, 1 hop", by_id(&spread, "-[:FEEDS]->")),
            ("forward, 1 to 3 hops", by_id(&spread, "-[:FEEDS*1..3]->")),
            ("backward, 1 hop", by_id(&spread, "<-[:FEEDS]-")),
            ("backward, 1 to 3 hops", by_id(&spread, "<-[:FEEDS*1..3]-")),
            ("the long row", by_id(&[long], "-[:FEEDS]->")),
            ("readers of the busy node", by_id(&[busy], "<-[:FEEDS]-")),
            (
                "readers of a target of the long row",
                by_id(&[5], "<-[:FEEDS]-"),
            ),
            (
                "all, forward",
                vec!["MATCH (a:Op)-[:FEEDS]->(b) RETURN count(b)".into()],
            ),
            (
                "all, backward",
                vec!["MATCH (a:Op)<-[:FEEDS]-(b) RETURN count(b)".into()],
            ),
        ] {
            let plans: Vec<_> = texts.iter().map(|text| parse(text).unwrap()).collect();
            let limit = usize::MAX;
            let mut visits = [0; 3];
            let mut results = [0; 3];
            let mut costs = [0; 3];
            costs[0] = cost(|| {
                for plan in &plans {
                    let report = plan.inspect(old, limit).unwrap();
                    visits[0] += report.visits;
                    results[0] += match report.result {
                        Projection::Nodes(nodes) => nodes.len(),
                        Projection::Ids(ids) => ids.len(),
                        Projection::Count(count) => count,
                    };
                }
            });
            for (at, graph) in (1..).zip(&graphs) {
                costs[at] = cost(|| {
                    for plan in &plans {
                        let answer = plan.run(graph, within(limit)).unwrap();
                        visits[at] += answer.visits;
                        results[at] += match answer.found {
                            Found::Nodes(nodes) => nodes.len(),
                            Found::Ids(ids) => ids.len(),
                            Found::Count(count) => count,
                        };
                    }
                });
            }
            assert!(visits == [visits[0]; 3] && results == [results[0]; 3]);
            let each = costs.map(|cost| cost / plans.len() as u64);
            let a_visit = costs.map(|cost| cost / visits[0] as u64);
            println!(
                "{name}: {} visits, {each:?} a query, {a_visit:?} a visit",
                visits[0] / plans.len()
            );
        }
        let plan = parse(&by_id(&[long], "-[:FEEDS]->")[0]).unwrap();
        let often = |ask: &dyn Fn() -> bool| {
            let times = 0..STARTS;
            cost(|| times.for_each(|_| assert!(ask()))) / STARTS
        };
        let refused = [
            often(&|| plan.inspect(old, 10).is_err()),
            often(&|| plan.run(&graphs[0], within(10)).is_err()),
            often(&|| plan.run(&graphs[1], within(10)).is_err()),
        ];
        println!("the long row, refused after 10 visits: {refused:?}");
    }
}
