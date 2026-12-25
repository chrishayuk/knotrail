# Observe

[Operations](README.md) · Evolve · Experimental · ordered2 and compute

Introduce a new input at the next tick.

| Before | After |
|---|---|
| North 100 | North reports 10 |

## Follow the Rust call

From the tutorial checkout run `cargo run --locked -p knotrail --example incremental --all-features`. Find this excerpt in [the full Rust example](../../examples/incremental.rs).

```rust
let trace = session.observe(&new, [(NORTH, 10.0)])?;
```

## In Workbench

Choose **Learn → Grid operations → Fail North** (step 3). Select a node to inspect its declared inputs and outcome. This replays the example without editing your open file.

## Cost and limits

One observation starts the tick. Replacing the earlier observation would change a different history.

[Return to the grid](README.md) · [Cookbook](../cookbook.md)
