# Replay

[Operations](README.md) · Evolve · Experimental · ordered2 and compute

Correct a past observation and follow the consequences forward.

| Before | After |
|---|---|
| Town 92.7 | Town 99.9 |

## Follow the Rust call

From the tutorial checkout run `cargo run --locked -p knotrail --example incremental --all-features`. Find this excerpt in [the full Rust example](../../examples/incremental.rs).

```rust
let trace = session.intervene(&new, 0, SOUTH, Some(90.0))?;
```

## In Workbench

Choose **Learn → Grid operations → Correct the past** (step 6). Select a node to inspect its declared inputs and outcome. This replays the example without editing your open file.

## Cost and limits

Two runs at tick 0 and three at tick 1. Looking only at the last tick would undercount the correction.

[Return to the grid](README.md) · [Cookbook](../cookbook.md)
