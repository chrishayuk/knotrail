# Filter

[Operations](README.md) · Navigate · 0.2 preview · bounded inspection

Test the endpoint without pruning intermediate stations.

| Before | After |
|---|---|
| Two paths to Town | Only East matches |

## Follow the Rust call

The [CLI](../../cli/src/main.rs) runs this Rust statement with a checked snapshot, query text and visit budget.

```rust
let r = checked(checked(cypher::parse(text))?.inspect(g, budget))?;
```

## Try the CLI

```bash
cargo build --locked -p knotrail-cli
target/debug/knotrail query workbench/Fixtures/supply.ktr 3 'MATCH (s {id:6})<-[:FEEDS]-(t) WHERE t.id = 4 RETURN t.id'
```

Expect `["4"]` in 3 visits. Reduce the budget to 2 to see refusal without partial output.

## In Workbench

Press **⌘O** and open `workbench/Fixtures/supply.ktr`. Paste the MATCH pattern above, set the visit limit and press **⌘Return**. The default twelve-node grid gives different results.

## Cost and limits

Both incoming slots are charged even though only one survives the filter.

[Return to the grid](README.md) · [Cookbook](../cookbook.md)
