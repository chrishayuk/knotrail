# Apply

[Operations](README.md) · Evolve · Experimental · ordered2 and compute

Publish an explicit graph edit for subsequent reads.

| Before | After |
|---|---|
| Upgrade at base | Upgrade at child |

## Follow the Rust call

From the tutorial checkout run `cargo run --locked -p knotrail --example incremental --all-features`. Find this excerpt in [the full Rust example](../../examples/incremental.rs).

```rust
repo.publish("upgrade", &second)?;
```

## In Workbench

Choose **Learn → Grid operations → Change a weight** (step 2). Select a node to inspect its declared inputs and outcome. This replays the example without editing your open file.

## Cost and limits

Check the expected parent before publication. A session must still revise to the new graph. Automatic proposal application remains experimental.

[Return to the grid](README.md) · [Cookbook](../cookbook.md)
