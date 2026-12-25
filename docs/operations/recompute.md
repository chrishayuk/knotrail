# Recompute

[Operations](README.md) · Optimise · Experimental · ordered2 and compute

Re-evaluate the reader of a changed line.

| Before | After |
|---|---|
| Six initial runs | One Town run |

## Follow the Rust call

From the tutorial checkout run `cargo run --locked -p knotrail --example incremental --all-features`. Find this excerpt in [the full Rust example](../../examples/incremental.rs).

```rust
let trace = session.revise(&new)?;
```

## In Workbench

Choose **Learn → Grid operations → Change a weight** (step 2). Select a node to inspect its declared inputs and outcome. This replays the example without editing your open file.

## Cost and limits

Check both the output and the run list. Editing an upstream source instead can affect a much larger region.

[Return to the grid](README.md) · [Cookbook](../cookbook.md)
