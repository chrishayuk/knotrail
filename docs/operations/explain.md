# Explain

[Operations](README.md) · Inspect · Experimental · ordered2 and compute

Identify why the standby line becomes active.

| Before | After |
|---|---|
| 9 below 50 | East receives 39 |

## Follow the Rust call

From the tutorial checkout run `cargo run --locked -p knotrail --example incremental --all-features`. Find this excerpt in [the full Rust example](../../examples/incremental.rs).

```rust
let reserves = call.inputs.iter().filter(|i| self.is_candidate(&i.edge));
```

## In Workbench

Choose **Learn → Grid operations → Demand Town** (step 4). Select a node to inspect its declared inputs and outcome. This replays the example without editing your open file.

## Cost and limits

East scans candidates after reading ordinary supply. A connected reserve alone does not prove it was selected.

[Return to the grid](README.md) · [Cookbook](../cookbook.md)
