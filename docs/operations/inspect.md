# Inspect

[Operations](README.md) · Query · 0.2 preview · bounded inspection

Check which graph supplied the result.

| Before | After |
|---|---|
| Local file | Root and visit count |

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

Press **⌘O** and open `workbench/Fixtures/supply.ktr`. Paste the MATCH pattern above, set the visit limit and press **⌘Return**. The default twelve-node grid gives different results.

## Cost and limits

Admission checks bytes separately from visits. Compare the root with a trusted value before acting.

[Return to the grid](README.md) · [Cookbook](../cookbook.md)
