# Trace

[Operations](README.md) · Inspect · Experimental · ordered2 and compute

Read the operations that ran, grouped by tick and node ID.

| Before | After |
|---|---|
| One edited wire | Only t0 Town |

## Follow the Rust call

From the tutorial checkout run `cargo run --locked -p knotrail --example incremental --all-features`. Find this excerpt in [the full Rust example](../../examples/incremental.rs).

```rust
let ran: Vec<_> = trace.costs().map(|(t, node, _)| [t, node]).collect();
```

## In Workbench

Choose **Learn → Grid operations → Change a weight** (step 2). Select a node to inspect its declared inputs and outcome. This replays the example without editing your open file.

## Cost and limits

The list has one entry per execution. It excludes cache lookup and opening costs.

[Return to the grid](README.md) · [Cookbook](../cookbook.md)
