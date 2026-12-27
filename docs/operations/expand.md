# Expand

[Operations](README.md) · Navigate · Preview · bounded inspection

Open one outgoing row and stop after the first hop.

| Before | After |
|---|---|
| North selected | East is 4 |

## Follow the Rust call

The [CLI](../../cli/src/answer.rs) runs this Rust statement with the graph of a commit, query text and limits.

```rust
let answer = checked(cypher::parse(text))?.run(graph, limits);
```

## Try the CLI

```bash
cargo build --locked -p knotrail-cli -p knotrail-convert
target/debug/knotrail-convert workbench/Fixtures/supply.ktr supply.db
target/debug/knotrail query supply.db main 2 'MATCH (s {id:1})-[:FEEDS]->(t) RETURN t.id'
```

Expect `["4"]` in 2 visits. Reduce the budget to 1 to see refusal without partial output.

## In Workbench

Choose **Learn → Grid operations → Query original grid…** and select **One hop**. Run the query, then lower the visit limit and retry. Press **⌘O** and open `workbench/Fixtures/supply.ktr`. Paste the MATCH pattern above, set the visit limit and press **⌘Return**. The default twelve-node grid gives different results.

## Cost and limits

One start and one slot cost two visits. Asking for one hop leaves Town outside the result.

[Return to the grid](README.md) · [Cookbook](../cookbook.md)
