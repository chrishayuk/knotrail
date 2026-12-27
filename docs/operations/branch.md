# Branch

[Operations](README.md) · Version · Experimental · ordered2 and compute

Give an experiment a separate head at the same starting point.

| Before | After |
|---|---|
| Main only | Upgrade also points to base |

## Follow the Rust call

From the tutorial checkout run `cargo run --locked -p knotrail --example incremental --all-features`. Find this excerpt in [the full Rust example](../../examples/incremental.rs).

```rust
repo.branch("upgrade", MAIN)?;
```

## In Workbench

Choose **Learn → Grid operations → Compare branches** (step 8). Select a node to inspect its declared inputs and outcome. This replays the example without editing your open file.

## Cost and limits

Creating the name leaves the graph shared. `branch_at` starts one at any earlier commit that was published. Reusing an existing name is unsafe. Check publication errors.

[Return to the grid](README.md) · [Cookbook](../cookbook.md)
