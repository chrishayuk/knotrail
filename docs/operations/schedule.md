# Schedule

[Operations](README.md) · Execute · Experimental · ordered2 and compute

Arrange work so an input is available before its reader runs.

| Before | After |
|---|---|
| East needs North | Town reads East |

## Follow the Rust call

From the tutorial checkout run `cargo run --locked -p knotrail --example incremental --all-features`. Find this excerpt in [the full Rust example](../../examples/incremental.rs).

```rust
let mut session = Session::new(Grid, &old, LIMITS)?;
```

## In Workbench

Choose **Learn → Grid operations → Run computation** (step 1). Select a node to inspect its declared inputs and outcome. This replays the example without editing your open file.

## Cost and limits

The session permits two workers and 1,000 operations. A refused pass must not expose partial results. Independent work can overlap.

[Return to the grid](README.md) · [Cookbook](../cookbook.md)
