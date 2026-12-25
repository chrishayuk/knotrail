# Node

[Operations](README.md) · Create · Experimental · ordered2 and compute

Give a component a place in the graph.

| Before | After |
|---|---|
| No East hub | East is node 4 |

## Follow the Rust call

From the tutorial checkout run `cargo run --locked -p knotrail --example incremental --all-features`. Find this excerpt in [the full Rust example](../../examples/incremental.rs).

```rust
edits.push(Edit::PutNode(id, Body::new(label, 1, &[])?));
```

## In Workbench

Choose **Learn → Grid operations → Run computation** (step 1). Select a node to inspect its declared inputs and outcome. This replays the example without editing your open file.

## Cost and limits

Allocate a body and a row. Reusing an ID would address the same occurrence.

[Return to the grid](README.md) · [Cookbook](../cookbook.md)
