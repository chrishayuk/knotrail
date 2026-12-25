# Propose

[Operations](README.md) · Evolve · Experimental · ordered2 and compute

Distinguish choosing a declared reserve from proposing a new edge.

| Before | After |
|---|---|
| Reserve declared | Existing use selected |

## Follow the Rust call

From the tutorial checkout run `cargo run --locked -p knotrail --example incremental --all-features`. Find this excerpt in [the full Rust example](../../examples/incremental.rs).

```rust
let is_short = Self::supply(call) < DEMAND;
```

The separate `engine/graph-edits` prototype at `fd1e45a` demonstrates structural proposals in `examples/learning.rs`. The grid tests selection only.

## In Workbench

Choose **Learn → Grid operations → Demand Town** (step 4). Select a node to inspect its declared inputs and outcome. This replays the example without editing your open file.

## Cost and limits

Selection scans candidate inputs. It cannot invent a new wire. General structural proposals require the separate learning experiment.

[Return to the grid](README.md) · [Cookbook](../cookbook.md)
