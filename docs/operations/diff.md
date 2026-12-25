# Diff

[Operations](README.md) · Version · Experimental · ordered2 and compute

Compare the same use in two graph revisions.

| Before | After |
|---|---|
| Use 6 at 0.8 | Use 6 at 0.9 |

## Follow the Rust call

From the tutorial checkout run `cargo run --locked -p knotrail --example incremental --all-features`. Find this excerpt in [the full Rust example](../../examples/incremental.rs).

```rust
for e in graph.row(node.id)?.uses() {
```

## In Workbench

Choose **Learn → Grid operations → Change a weight** (step 2). Select a node to inspect its declared inputs and outcome. This replays the example without editing your open file.

## Cost and limits

Collecting the full trace scans eight uses here. Compare IDs, owners, slots and weights before inferring what changed.

[Return to the grid](README.md) · [Cookbook](../cookbook.md)
