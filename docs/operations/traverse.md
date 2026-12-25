# Traverse

[Operations](README.md) · Navigate · 0.2 preview · bounded inspection

Follow supply from North through East to Town.

| Before | After |
|---|---|
| Start at 1 | Two hops reach 6 |

## Follow the Rust call

The [CLI](../../cli/src/main.rs) runs this Rust statement with a checked snapshot, query text and visit budget.

```rust
let r = checked(checked(cypher::parse(text))?.inspect(g, budget))?;
```

## Try the CLI

```bash
cargo build --locked -p knotrail-cli
target/debug/knotrail query workbench/Fixtures/supply.ktr 3 'MATCH (s {id:1})-[:FEEDS*2..2]->(t) RETURN t.id'
```

Expect `["6"]` in 3 visits. Reduce the budget to 2 to see refusal without partial output.

## In Workbench

Choose **Learn → Grid operations → Query original grid…** and select **Two hops**. Run the query, then lower the visit limit and retry. Press **⌘O** and open `workbench/Fixtures/supply.ktr`. Paste the MATCH pattern above, set the visit limit and press **⌘Return**. The default twelve-node grid gives different results.

## Cost and limits

One start and two slots cost three visits. A budget of two refuses the entire result.

[Return to the grid](README.md) · [Cookbook](../cookbook.md)
