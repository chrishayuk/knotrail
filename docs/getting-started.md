# Getting started with Knotrail 0.3

## Five minutes with the grid

In a source checkout containing the [grid tour](operations/README.md), run these commands from the root with stable Rust and a C compiler.

```bash
cargo run --locked -p knotrail --example incremental --all-features
cargo build --locked -p knotrail-cli
target/debug/knotrail query workbench/Fixtures/supply.ktr 3 'MATCH (s {id:1})-[:FEEDS*2..2]->(t) RETURN t.id'
```

Follow North (1) through East (4) to Town (6). The query returns `["6"]` in three visits. Try two visits and watch the query refuse. Now find the one-run weight change in the Rust output. A query follows the **supply** arrows. An operation reads **inputs** in the other direction.

This six-node tutorial includes a read-only inspection snapshot with values in tenths. The released CLI commands below create a different, twelve-node grid. [Try three more applications](cookbook.md).

Choose the CLI to explore a graph, the Rust library to embed traversal or [Workbench](../workbench/README.md) for a visual trace. The first build downloads dependencies. Once built, the example runs offline.

## Install the CLI

Use current stable Rust with Cargo and a C compiler. The library declares Rust 1.88 as its minimum. The CLI builds SQLite from source. These examples assume a POSIX shell and Cargo's binary directory on PATH.

```sh
cargo install --locked knotrail-cli
knotrail --version
```

Expect `knotrail 0.5.2`. With an existing checkout, use `cargo install --locked --path cli` from the root instead.

## Follow two wires

Run these commands in an empty directory. Knotrail refuses to overwrite existing snapshot or HTML files.

```sh
knotrail demo grid.ktr
knotrail inspect grid.ktr
knotrail query grid.ktr 4 'MATCH (s {id:1})-[:FEEDS]->(t) RETURN t.id'
knotrail query grid.ktr 4 'MATCH (s {id:4})<-[:FEEDS]-(t) RETURN t.id'
knotrail query grid.ktr 10 'MATCH (s {id:1})-[:FEEDS*2..2]->(t) RETURN t.id'
knotrail view grid.ktr grid.html
```

The graph contains 12 nodes and 16 uses. Each query includes a root, visit count and result array.

| Direction | Expected IDs in order | Visits |
|---|---|---:|
| From Generator 1 | 4, 4, 5 | 4 |
| Into Switch 4 | 1, 1, 3 | 4 |
| Exactly two hops from Generator 1 | 6, 7, 6, 7, 7, 8 | 10 |

Open `grid.html` locally. Select Generator 1 and compare its first two slots. Their targets match but their weights differ. The CLI's [revision tutorial](cli.md) changes only the middle slot and recovers the original graph byte for byte.

## Run a graph that waits

Experimental. The demo is an order that needs a price and two of three approvals.

```sh
knotrail live demo shop
knotrail live observe shop ada=1 price=2.5
knotrail live observe shop grace=1
```

After the second command `payment` names `grace` and `edsger` under `waits_for`. After the third it is 30. [Continue with a graph that changes itself](cli.md#run-a-graph-that-waits-and-changes).

## Embed a traversal

Create a Rust binary with `cargo new circuit`. In its directory, run the following command.

```sh
cargo add knotrail@0.4
```

Replace `src/main.rs` with this program and run `cargo run`. The first row supplies a direct weight of 0.5. The second hop contributes 0.5 × 0.5 × 0.25.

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

Use [the circuit example](../examples/circuit.rs) for a complete resident application. The [persistent grid](../examples/grid.rs) shows encoding, validation, traversal and journal operations. Enable `query` and `sqlite` to use both optional layers. Each enables `snapshot`.
