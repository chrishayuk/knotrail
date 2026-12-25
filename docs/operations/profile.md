# Profile

[Operations](README.md) · Inspect · Experimental · ordered2 and compute

Measure the work across every affected tick.

| Before | After |
|---|---|
| Three final runs | Five total runs |

## Follow the Rust call

From the tutorial checkout run `cargo run --locked -p knotrail --example incremental --all-features`. Find this excerpt in [the full Rust example](../../examples/incremental.rs).

```rust
let ran: Vec<_> = trace.costs().map(|(t, node, _)| [t, node]).collect();
```

## In Workbench

Choose **Learn → Grid operations → Correct the past** (step 6). Select a node to inspect its declared inputs and outcome. This replays the example without editing your open file.

## Cost and limits

Count calls separately from elapsed time. A run count cannot establish speedup or memory consumption.

[Return to the grid](README.md) · [Cookbook](../cookbook.md)
