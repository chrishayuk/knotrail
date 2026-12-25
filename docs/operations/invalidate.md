# Invalidate

[Operations](README.md) · Optimise · Experimental · ordered2 and compute

Mark work affected by a change before requesting it.

| Before | After |
|---|---|
| Tick 0 complete | Tick 1 pending |

## Follow the Rust call

From the tutorial checkout run `cargo run --locked -p knotrail --example incremental --all-features`. Find this excerpt in [the full Rust example](../../examples/incremental.rs).

```rust
let trace = session.observe(&new, [(NORTH, 10.0)])?;
```

## In Workbench

Choose **Learn → Grid operations → Fail North** (step 3). Select a node to inspect its declared inputs and outcome. This replays the example without editing your open file.

## Cost and limits

Recording the new observation in demand mode runs zero operations. Deferral still requires bookkeeping.

[Return to the grid](README.md) · [Cookbook](../cookbook.md)
