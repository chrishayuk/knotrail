# Update

[Operations](README.md) · Mutate · Experimental · ordered2 and compute

Change the contribution of East without changing its supplier.

| Before | After |
|---|---|
| Town 129.6 | Town 138.6 |

## Follow the Rust call

From the tutorial checkout run `cargo run --locked -p knotrail --example incremental --all-features`. Find this excerpt in [the full Rust example](../../examples/incremental.rs).

```rust
let stronger = Edit::ReplaceEdge(line(TOWN_FROM_EAST, EAST, 0.9, FEEDS)?);
```

## In Workbench

Choose **Learn → Grid operations → Change a weight** (step 2). Select a node to inspect its declared inputs and outcome. This replays the example without editing your open file.

## Cost and limits

Only Town executes again. Publishing the revision and inspecting dependencies have additional costs.

[Return to the grid](README.md) · [Cookbook](../cookbook.md)
