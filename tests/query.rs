#![cfg(feature = "query")]
use knotrail::{cypher::parse, pin, snapshot::*, Error, Filter, Output, Projection, Query};
#[test]
fn both_directions_use_stable_slots_and_one_plan() {
    let n = |id| Node {
        id,
        label: "Device",
        origin: id,
        value: 1,
    };
    let e = |target, role| Edge {
        target,
        role,
        port: 0,
        weight: 1.,
        origin: 1,
    };
    let bytes = encode(
        &[
            (n(1), &[e(2, "LINK"), e(3, "SKIP"), e(2, "LINK")]),
            (n(2), &[e(1, "LINK")]),
            (n(3), &[]),
        ],
        [0; 32],
        1024,
    )
    .unwrap();
    let g = Snapshot::open(&bytes, pin(&bytes), 1024).unwrap();
    let q = parse("MATCH (a:Device {id:1})-[:LINK*1..3]->(b) WHERE b.id=2 RETURN b.id").unwrap();
    assert_eq!(
        q,
        Query {
            from: Filter {
                label: Some("Device".into()),
                id: Some(1)
            },
            to: Filter {
                label: None,
                id: Some(2)
            },
            role: "LINK".into(),
            reverse: false,
            min: 1,
            max: 3,
            output: Output::Id
        }
    );
    let r = q.inspect(g, 12).unwrap();
    assert_eq!(r.visits, 12);
    assert_eq!(r.result, Projection::Ids(vec![2; 4]));
    assert_eq!(q.inspect(g, 11), Err(Error::Limit));
    assert_eq!(q.inspect(g, 12).unwrap(), r);
    let incoming = parse("MATCH (v {id:2})<-[:LINK]-(u) RETURN count(u)").unwrap();
    assert_eq!(incoming.inspect(g, 3).unwrap().result, Projection::Count(2));
    assert_eq!(
        parse("MATCH (a {id:4})-[:LINK]->(b) RETURN b")
            .unwrap()
            .inspect(g, 1)
            .unwrap()
            .result,
        Projection::Nodes(vec![])
    );
    assert_eq!(
        parse("MATCH (a)-[:LINK]->(b) RETURN count(b)")
            .unwrap()
            .inspect(g, 7)
            .unwrap()
            .result,
        Projection::Count(3)
    );
}
