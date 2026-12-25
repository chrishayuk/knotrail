# Demand

[Operations](README.md) · Execute · Experimental · ordered2 and compute

Ask for a pending value and let the engine resolve its prerequisites.

| Before | After |
|---|---|
| Town pending | Town 92.7 |

## Follow the Rust call

From the tutorial checkout run `cargo run --locked -p knotrail --example incremental --all-features`. Find this excerpt in [the full Rust example](../../examples/incremental.rs).

```rust
let trace = session.demand(&new, 1, [TOWN])?;
```

## In Workbench

Choose **Learn → Grid operations → Demand Town** (step 4). Select a node to inspect its declared inputs and outcome. This replays the example without editing your open file.

## Cost and limits

Five operations execute at tick 1. A missing result must remain distinguishable from numerical zero.

[Return to the grid](README.md) · [Cookbook](../cookbook.md)
