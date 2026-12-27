# Match

[Operations](README.md) · Query · Preview · bounded inspection

Ask for a typed connection rather than every neighbour.

| Before | After |
|---|---|
| Reserve selected | No FEEDS match |

## Follow the Rust call

The [CLI](../../cli/src/answer.rs) runs this Rust statement with the graph of a commit, query text and limits.

```rust
let answer = checked(cypher::parse(text))?.run(graph, limits);
```

## Try the CLI

```bash
cargo build --locked -p knotrail-cli -p knotrail-convert
target/debug/knotrail-convert workbench/Fixtures/supply.ktr supply.db
target/debug/knotrail query supply.db main 2 'MATCH (s {id:3})-[:FEEDS]->(t) RETURN t.id'
```

Expect `[]` in 2 visits. Reduce the budget to 1 to see refusal without partial output.

## In Workbench

Press **⌘O** and open `workbench/Fixtures/supply.ktr`. Paste the MATCH pattern above, set the visit limit and press **⌘Return**. The default twelve-node grid gives different results.

## Cost and limits

The RESERVE slot is still inspected. An empty result and a budget refusal are different outcomes.

[Return to the grid](README.md) · [Cookbook](../cookbook.md)
