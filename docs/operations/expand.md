# Expand

[Operations](README.md) · Navigate · 0.2 preview · bounded inspection

Open one outgoing row and stop after the first hop.

| Before | After |
|---|---|
| North selected | East is 4 |

## Follow the Rust call

The [CLI](../../cli/src/main.rs) runs this Rust statement with a checked snapshot, query text and visit budget.

```rust
let r = checked(checked(cypher::parse(text))?.inspect(g, budget))?;
```

## Try the CLI

```bash
cargo build --locked -p knotrail-cli
target/debug/knotrail query workbench/Fixtures/supply.ktr 2 'MATCH (s {id:1})-[:FEEDS]->(t) RETURN t.id'
```

Expect `["4"]` in 2 visits. Reduce the budget to 1 to see refusal without partial output.

## In Workbench

Choose **Learn → Grid operations → Query original grid…** and select **One hop**. Run the query, then lower the visit limit and retry. Press **⌘O** and open `workbench/Fixtures/supply.ktr`. Paste the MATCH pattern above, set the visit limit and press **⌘Return**. The default twelve-node grid gives different results.

## Cost and limits

One start and one slot cost two visits. Asking for one hop leaves Town outside the result.

[Return to the grid](README.md) · [Cookbook](../cookbook.md)
