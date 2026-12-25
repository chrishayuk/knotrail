# Project

[Operations](README.md) · Query · 0.2 preview · bounded inspection

Return just the number of incoming FEEDS paths.

| Before | After |
|---|---|
| East and West | Count 2 |

## Follow the Rust call

The [CLI](../../cli/src/main.rs) runs this Rust statement with a checked snapshot, query text and visit budget.

```rust
let r = checked(checked(cypher::parse(text))?.inspect(g, budget))?;
```

## Try the CLI

```bash
cargo build --locked -p knotrail-cli
target/debug/knotrail query workbench/Fixtures/supply.ktr 3 'MATCH (s {id:6})<-[:FEEDS]-(t) RETURN count(t)'
```

Expect `2` in 3 visits. Reduce the budget to 2 to see refusal without partial output.

## In Workbench

Press **⌘O** and open `workbench/Fixtures/supply.ktr`. Paste the MATCH pattern above, set the visit limit and press **⌘Return**. The default twelve-node grid gives different results.

## Cost and limits

Counting still reads both slots. Parallel paths would contribute separately.

[Return to the grid](README.md) · [Cookbook](../cookbook.md)
