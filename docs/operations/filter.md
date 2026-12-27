# Filter

[Operations](README.md) · Navigate · Preview · bounded inspection

Test the endpoint without pruning intermediate stations.

| Before | After |
|---|---|
| Two paths to Town | Only East matches |

## Follow the Rust call

The [CLI](../../cli/src/answer.rs) runs this Rust statement with the graph of a commit, query text and limits.

```rust
let answer = checked(cypher::parse(text))?.run(graph, limits);
```

## Try the CLI

```bash
cargo build --locked -p knotrail-cli -p knotrail-convert
target/debug/knotrail-convert workbench/Fixtures/supply.ktr supply.db
target/debug/knotrail query supply.db main 3 'MATCH (s {id:6})<-[:FEEDS]-(t) WHERE t.id = 4 RETURN t.id'
```

Expect `["4"]` in 3 visits. Reduce the budget to 2 to see refusal without partial output.

## In Workbench

Press **⌘O** and open `workbench/Fixtures/supply.ktr`. Paste the MATCH pattern above, set the visit limit and press **⌘Return**. The default twelve-node grid gives different results.

## Cost and limits

Both incoming slots are charged even though only one survives the filter.

[Return to the grid](README.md) · [Cookbook](../cookbook.md)
