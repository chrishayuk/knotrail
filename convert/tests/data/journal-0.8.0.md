# journal-0.8.0.db

An ordered1 journal of six revisions, written on 27 December 2026 by knotrail 0.8.0 as crates.io has it (checksum `6496327ed5c968ebb9d4aea53ddbc04f8a40916ea5620dd3729567da08f45d1b`). No code of this tree took part. `convert/tests/convert.rs` converts it, so that the converter is tested on bytes that its own tests did not write.

| Revision | Root | Bytes | What changed |
|---:|---|---:|---|
| 1 | `23c9fa7538d69c26b0606a3bcd3d741f8b8b09c7e913bf6611dae8a7529a101d` | 864 | Five nodes. Node 1 uses node 2 twice, one weight is -0.0 |
| 2 | `1f4114fe0a4154fef258e90117bac49528e44afefdbc083cd251a5471aff9a05` | 864 | The weight of one use |
| 3 | `d6e96efd900b97df1cb0a73fcdd80c254c68a148fa97da4cbbaefb13d8971547` | 1124 | Node 9 comes, with two equal uses of node 4, and node 4 uses it |
| 4 | `76836f9a40f4d856c5bf7b02bf3baf9d96802f1de842a7b4e94fc5450f88126e` | 800 | Node 3 goes with its uses and the use of it. One of the two equal uses of node 1 goes |
| 5 | `6c6403af5f9df0360f5ff3d495ff9b05602db3874f0a04656943cd9b6d0ef483` | 864 | Two rows change: node 1 gets a use in front of the one it has, and the second use of node 9 gets another target |
| 6 | `a5375e585706b4b545bce2fe893b2c2588d8b6a765583adb6e167f19136bc74d` | 864 | Node 4 gets another label and value |

It was made by this program, in a package of its own whose only dependency is `knotrail = { version = "=0.8.0", features = ["snapshot", "sqlite"] }`, run with the name of the file to write:

```rust
//! Writes an ordered1 journal with knotrail 0.8.0 from crates.io.
use knotrail::{
    journal::Journal,
    pin,
    snapshot::{encode, Edge, Node},
    Pin,
};

const LIMIT: usize = 1 << 20;

type Row = (u64, &'static str, i64, Vec<(u64, u32, &'static str, f64)>);

fn bytes(rows: &[Row], parent: Pin) -> Vec<u8> {
    let edges: Vec<Vec<Edge>> = rows
        .iter()
        .map(|(id, _, _, uses)| {
            let edge = |(target, port, role, weight): &(u64, u32, &'static str, f64)| Edge {
                target: *target,
                port: *port,
                role,
                weight: *weight,
                origin: *id,
            };
            uses.iter().map(edge).collect()
        })
        .collect();
    let rows: Vec<_> = rows
        .iter()
        .zip(&edges)
        .map(|((id, label, value, _), edges)| {
            let node = Node {
                id: *id,
                label,
                value: *value,
                origin: *id,
            };
            (node, &edges[..])
        })
        .collect();
    encode(&rows, parent, LIMIT).unwrap()
}
fn main() {
    let file = std::env::args().nth(1).expect("a file to write");
    let first: Vec<Row> = vec![
        (1, "Pump", 10, vec![(2, 0, "FEEDS", 1.0), (2, 0, "FEEDS", 1.0), (3, 1, "SPARE", 0.5)]),
        (2, "Tank", 20, vec![(4, 0, "FEEDS", 0.25)]),
        (3, "Tank", 30, vec![(4, 0, "FEEDS", -0.0), (5, 0, "FEEDS", 2.0)]),
        (4, "Valve", 40, vec![]),
        (5, "Valve", 50, vec![(1, 0, "RETURNS", 1.0)]),
    ];
    // A weight changes.
    let mut second = first.clone();
    second[1].3[0].3 = 0.75;
    // A node comes, with a use of it and two equal uses of its own.
    let mut third = second.clone();
    third.push((9, "Pump", 90, vec![(4, 2, "FEEDS", 1.5), (4, 2, "FEEDS", 1.5)]));
    third[3].3.push((9, 0, "RETURNS", 1.0));
    // A node goes, with the uses of it. One of two equal uses goes too.
    let mut fourth = third.clone();
    fourth.remove(2);
    fourth[0].3 = vec![(2, 0, "FEEDS", 1.0)];
    // A row is turned round, and a use moves to another target.
    let mut fifth = fourth.clone();
    fifth[4].3 = vec![(4, 2, "FEEDS", 1.5), (2, 2, "FEEDS", 1.5)];
    fifth[3].3 = vec![(1, 0, "RETURNS", 1.0)];
    fifth[0].3 = vec![(4, 3, "SPARE", 0.5), (2, 0, "FEEDS", 1.0)];
    // A node gets another label and value.
    let mut sixth = fifth.clone();
    sixth[2].1 = "Gate";
    sixth[2].2 = -40;

    let mut journal = Journal::open(std::path::Path::new(&file), LIMIT).unwrap();
    let mut parent = Pin::default();
    for rows in [first, second, third, fourth, fifth, sixth] {
        let bytes = bytes(&rows, parent);
        let root = journal.publish(parent, &bytes).unwrap();
        assert_eq!(root, pin(&bytes));
        let hex: String = root.iter().map(|b| format!("{b:02x}")).collect();
        println!("{hex} {}", bytes.len());
        parent = root;
    }
    assert_eq!(journal.head().unwrap(), parent);
    assert_eq!(journal.audit(parent, 6).unwrap(), 6);
}
```
