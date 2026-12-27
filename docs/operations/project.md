# Project

[Operations](README.md) · Query · Preview · bounded inspection

Return just the number of incoming FEEDS paths.

| Before | After |
|---|---|
| East and West | Count 2 |

## Follow the Rust call

The [CLI](../../cli/src/answer.rs) runs this Rust statement with the graph of a commit, query text and limits.

```rust
let answer = checked(cypher::parse(text))?.run(graph, limits);
```

## Try the CLI

```bash
cargo build --locked -p knotrail-cli -p knotrail-convert
target/debug/knotrail-convert workbench/Fixtures/supply.ktr supply.db
target/debug/knotrail query supply.db main 3 'MATCH (s {id:6})<-[:FEEDS]-(t) RETURN count(t)'
```

Expect `2` in 3 visits. Reduce the budget to 2 to see refusal without partial output.

## In Workbench

Press **⌘O** and open `workbench/Fixtures/supply.ktr`. Paste the MATCH pattern above, set the visit limit and press **⌘Return**. The default twelve-node grid gives different results.

## Cost and limits

Counting still reads both slots. Parallel paths would contribute separately.

[Return to the grid](README.md) · [Cookbook](../cookbook.md)
