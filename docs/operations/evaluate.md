# Evaluate

[Operations](README.md) · Execute · Experimental · ordered2 and compute

Compute a value using the ordered inputs selected by the consumer.

| Before | After |
|---|---|
| 90 and 72 | Town 129.6 |

## Follow the Rust call

From the tutorial checkout run `cargo run --locked -p knotrail --example incremental --all-features`. Find this excerpt in [the full Rust example](../../examples/incremental.rs).

```rust
call.inputs.iter().filter_map(flow).sum()
```

## In Workbench

Choose **Learn → Grid operations → Run computation** (step 1). Select a node to inspect its declared inputs and outcome. This replays the example without editing your open file.

## Cost and limits

Each present term contributes once. Reordering floating-point additions can change bits. Unknown labels fail the grid operation.

[Return to the grid](README.md) · [Cookbook](../cookbook.md)
