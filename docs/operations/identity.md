# Identity

[Operations](README.md) · Create · Experimental · ordered2 and compute

Keep the name of a connection across a change.

| Before | After |
|---|---|
| Use 6 at 0.8 | Use 6 at 0.9 |

## Follow the Rust call

From the tutorial checkout run `cargo run --locked -p knotrail --example incremental --all-features`. Find this excerpt in [the full Rust example](../../examples/incremental.rs).

```rust
let stronger = Edit::ReplaceEdge(line(TOWN_FROM_EAST, EAST, 0.9, FEEDS)?);
```

## In Workbench

Choose **Learn → Grid operations → Change a weight** (step 2). Select a node to inspect its declared inputs and outcome. This replays the example without editing your open file.

## Cost and limits

Compare the revision and use together. A weight alone cannot identify which of two parallel wires changed.

[Return to the grid](README.md) · [Cookbook](../cookbook.md)
