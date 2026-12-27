# Getting started with Knotrail

## Five minutes with the grid

In a source checkout containing the [grid tour](operations/README.md), run these commands from the root with stable Rust and a C compiler.

```bash
cargo run --locked -p knotrail --example incremental --all-features
cargo build --locked -p knotrail-cli -p knotrail-convert
target/debug/knotrail-convert workbench/Fixtures/supply.ktr supply.db
target/debug/knotrail query supply.db main 3 'MATCH (s {id:1})-[:FEEDS*2..2]->(t) RETURN t.id'
```

Follow North (1) through East (4) to Town (6). The query returns `["6"]` in three visits. Try two visits and watch the query refuse. Now find the one-run weight change in the Rust output. A query follows the **supply** arrows. An operation reads **inputs** in the other direction.

This six-node tutorial includes a graph for inspection with values in tenths. The commands below create a different, twelve-node grid. [Try three more applications](cookbook.md).

Choose the CLI to explore a graph, the Rust library for [a program of your own](#write-a-program-that-recalculates) or [Workbench](../workbench/README.md) for a visual trace. The first build downloads dependencies. Once built, the example runs offline.

## Install the CLI

Use current stable Rust with Cargo and a C compiler. The library declares Rust 1.88 as its minimum. The CLI builds SQLite from source. These examples assume a POSIX shell and Cargo's binary directory on PATH.

```sh
cargo install --locked knotrail-cli
knotrail --version
```

Expect `knotrail 0.8.0`. With an existing checkout, use `cargo install --locked --path cli` from the root instead. **This page describes the checkout.** The commands for graphs changed since v0.8.0, whose [own guide](https://github.com/chrishayuk/knotrail/blob/v0.8.0/docs/getting-started.md) has the earlier ones.

## Follow two wires

Run these commands in an empty directory. Knotrail refuses to overwrite existing files.

```sh
knotrail demo grid.db
knotrail inspect grid.db
knotrail query grid.db main 4 'MATCH (s {id:1})-[:FEEDS]->(t) RETURN t.id'
knotrail query grid.db main 4 'MATCH (s {id:4})<-[:FEEDS]-(t) RETURN t.id'
knotrail query grid.db main 10 'MATCH (s {id:1})-[:FEEDS*2..2]->(t) RETURN t.id'
knotrail view grid.db main grid.html
```

The graph contains 12 occurrences and 16 uses, and `main` is its branch. Each query says which commit it asked, how many visits it took and the result.

| Direction | Expected IDs in order | Visits |
|---|---|---:|
| From Generator 1 | 4, 4, 5 | 4 |
| Into Switch 4 | 1, 1, 3 | 4 |
| Exactly two hops from Generator 1 | 6, 7, 6, 7, 7, 8 | 10 |

Open `grid.html` locally. Select Generator 1 and compare its first two slots. Their targets match but their weights differ. The CLI's [revision tutorial](cli.md) changes only the middle slot and then asks the graph as it was before.

## Run a graph that waits

Experimental. The demo is an order that needs a price and two of three approvals.

```sh
knotrail live demo shop
knotrail live observe shop ada=1 price=2.5
knotrail live observe shop grace=1
```

After the second command `payment` names `grace` and `edsger` under `waits_for`. After the third it is 30. [Continue with a graph that changes itself](cli.md#run-a-graph-that-waits-and-changes).

## Write a program that recalculates

Create a Rust binary with `cargo new bill`. In its directory, run the following command.

```sh
cargo add knotrail@0.8 --features compute
```

Replace `src/main.rs` with this program. It adds up a bill of three numbers and two steps.

```rust
use knotrail::{compute::*, ordered2::*, pin, Pin};
use std::error::Error;

/// Your rules. Knotrail decides when to use them.
struct Bill;
impl Operations for Bill {
    type Value = i64;
    type Error = &'static str;

    /// Change this when the rules change.
    fn version(&self) -> Pin {
        pin(b"bill 1")
    }
    /// Two values are the same if this is the same.
    fn identity(&self, value: &i64) -> Pin {
        pin(&value.to_le_bytes())
    }
    fn run(&self, call: Call<'_, i64>) -> Result<i64, &'static str> {
        let step = call.node.record;
        println!("  working out {}", step.label);
        let read: Vec<i64> = call
            .inputs
            .iter()
            .filter_map(|i| i.value().copied())
            .collect();
        match (step.label, &read[..]) {
            ("Goods", [price, quantity]) => Ok(price * quantity),
            ("Total", [goods, delivery]) => Ok(goods + delivery),
            _ => match step.get("is") {
                Some(Value::Int(number)) => Ok(number),
                _ => Err("a number is missing"),
            },
        }
    }
}

fn number(id: u64, name: &str, is: i64) -> Result<Edit, Box<dyn Error>> {
    Ok(Edit::PutNode(
        id,
        Body::new(name, 1, &[("is", Value::Int(is))])?,
    ))
}
fn step(id: u64, name: &str, reads: [u64; 2]) -> Result<[Edit; 2], Box<dyn Error>> {
    let mut row = vec![];
    for (slot, target) in (0..).zip(reads) {
        let body = Body::new("READS", 1, &[])?;
        row.push(EdgeDecl {
            id: id * 10 + slot,
            target,
            port: 0,
            weight: 1.0,
            body,
        });
    }
    Ok([
        Edit::PutNode(id, Body::new(name, 1, &[])?),
        Edit::SetRow(id, row),
    ])
}

fn main() -> Result<(), Box<dyn Error>> {
    const TOTAL: u64 = 5;
    // Three numbers, and two steps that read them.
    let mut edits = vec![
        number(1, "Price", 10)?,
        number(2, "Quantity", 3)?,
        number(3, "Delivery", 4)?,
    ];
    edits.extend(step(4, "Goods", [1, 2])?);
    edits.extend(step(TOTAL, "Total", [4, 3])?);

    let mut store = Store::new();
    let first = commit(&store, &[], &edits)?.admit(&mut store)?;
    let options = Options {
        remembered: 1 << 20,
        ..Options::DEFAULT
    };

    println!("First run");
    let mut bill = Session::new(Bill, &Graph::open(&store, first)?, options)?;
    bill.observe(&Graph::open(&store, first)?, [])?;
    println!("  total {:?}", bill.value(0, TOTAL));

    println!("Delivery now costs 5");
    let dearer = [number(3, "Delivery", 5)?];
    let second = commit(&store, &[first], &dearer)?.admit(&mut store)?;
    bill.revise(&Graph::open(&store, second)?)?;
    println!("  total {:?}", bill.value(0, TOTAL));

    println!("Back to the first version");
    bill.revise(&Graph::open(&store, first)?)?;
    println!("  total {:?}", bill.value(0, TOTAL));
    Ok(())
}
```

Before you run it with `cargo run`, predict which steps run when only the delivery changes.

```text
First run
  working out Price
  working out Quantity
  working out Delivery
  working out Goods
  working out Total
  total Some(34)
Delivery now costs 5
  working out Delivery
  working out Total
  total Some(35)
Back to the first version
  total Some(34)
```

The goods were not worked out again. Going back runs nothing, because the earlier results were kept. `compute` is experimental, so its API can still change. [How it works](compute.md) · [An operation that waits](../examples/approvals.rs) · [One that depends on nothing being there](../examples/blockers.rs)

## Embed a traversal

Without any feature the library has no dependencies and walks rows that you already have. Add it with `cargo add knotrail@0.8`. The first row supplies a direct weight of 0.5. The second hop contributes 0.5 × 0.5 × 0.25.

```rust
fn main() {
    let rows = [vec![(1usize, 0.5)], vec![(2, 0.25)], vec![]];
    let mut seen = Vec::new();
    knotrail::visit(
        &[0], Some(0.5),
        |i| rows.get(i).ok_or("unknown occurrence"),
        |id| id,
        |_, first, second, weight| {
            seen.push((second.unwrap_or(first), weight));
            Ok(())
        },
    ).unwrap();
    assert_eq!(seen, [(1, 0.5), (2, 0.0625)]);
    println!("{seen:?}");
}
```

Use [the circuit example](../examples/circuit.rs) for a complete resident application. The [persistent grid](../examples/grid.rs) shows encoding, validation, traversal and journal operations. Enable `query`, `sqlite` and `snapshot` to use both optional layers.
