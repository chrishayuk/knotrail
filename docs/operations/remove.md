# Remove

[Operations](README.md) · Mutate · Experimental · ordered2 and compute

Withdraw an earlier correction while keeping the graph intact.

| Before | After |
|---|---|
| South override 90 | Original 80 |

## Follow the Rust call

From the tutorial checkout run `cargo run --locked -p knotrail --example incremental --all-features`. Find this excerpt in [the full Rust example](../../examples/incremental.rs).

```rust
let trace = session.intervene(&new, 0, SOUTH, None)?;
```

## In Workbench

Choose **Learn → Grid operations → Remove override** (step 7). Select a node to inspect its declared inputs and outcome. This replays the example without editing your open file.

## Cost and limits

Zero additional runs in this trace depend on retained causes. This removes an override, leaving every wire intact.

[Return to the grid](README.md) · [Cookbook](../cookbook.md)
