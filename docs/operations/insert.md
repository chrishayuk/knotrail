# Insert

[Operations](README.md) · Mutate · 0.2 visitor · application-owned edit

Add a new target so a rerouted build can finish.

| Before | After |
|---|---|
| Missing tool 4 | Two valid targets |

## Follow the Rust call

From the tutorial checkout run `cargo run --locked -p knotrail --example recipes --all-features`. Find this excerpt in [the full Rust example](../../examples/recipes.rs).

```rust
updated.push(vec![]);
```

## In Workbench

Use **Power grid → Repoint** on slot 1 of Generator 1. Choose 5 and compare the old revision. The build recipe also checks missing targets in Rust.

## Cost and limits

Append one empty terminal row. The recipe checks terminal existence because a two-hop visitor need not open it.

[Return to the grid](README.md) · [Cookbook](../cookbook.md)
