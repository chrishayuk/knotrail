# Reverse

[Operations](README.md) · Navigate · Preview · bounded inspection

Find suppliers by starting at the consumer.

| Before | After |
|---|---|
| Town selected | East and West |

## Follow the Rust call

The [CLI](../../cli/src/answer.rs) runs this Rust statement with the graph of a commit, query text and limits.

```rust
let answer = checked(cypher::parse(text))?.run(graph, limits);
```

## Try the CLI

```bash
cargo build --locked -p knotrail-cli -p knotrail-convert
target/debug/knotrail-convert workbench/Fixtures/supply.ktr supply.db
target/debug/knotrail query supply.db main 3 'MATCH (s {id:6})<-[:FEEDS]-(t) RETURN t.id'
```

Expect `["4", "5"]` in 3 visits. Reduce the budget to 2 to see refusal without partial output.

## In Workbench

Choose **Learn → Grid operations → Query original grid…** and select **Reverse**. Run the query, then lower the visit limit and retry. Press **⌘O** and open `workbench/Fixtures/supply.ktr`. Paste the MATCH pattern above, set the visit limit and press **⌘Return**. The default twelve-node grid gives different results.

## Cost and limits

One start and two incoming slots cost three visits. The inverse order belongs to this snapshot profile.

[Return to the grid](README.md) · [Cookbook](../cookbook.md)
