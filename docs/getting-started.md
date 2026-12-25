# Getting started with Knotrail 0.1

Choose the CLI to explore a graph, the Rust library to embed traversal or [Workbench](../workbench/README.md) for a visual trace. The first build needs access to Git and dependencies. Once built, the example runs offline.

## Install the CLI

Use current stable Rust with Cargo, Git and a C compiler. The library declares Rust 1.88 as its minimum. The CLI builds SQLite from source. These examples assume a POSIX shell and Cargo's binary directory on PATH.

```sh
cargo install --git https://github.com/chrishayuk/knotrail.git --tag v0.1.0 --locked knotrail-cli
knotrail --version
```

Expect `knotrail 0.1.0`. With an existing checkout, use `cargo install --locked --path cli` from the root instead.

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

## Embed a traversal

Create a Rust binary with `cargo new circuit`. In its directory, run the following command.

```sh
cargo add knotrail --git https://github.com/chrishayuk/knotrail.git --tag v0.1.0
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
