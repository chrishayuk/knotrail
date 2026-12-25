# Repoint

[Operations](README.md) · Mutate · 0.2 visitor · application-owned edit

Redirect one link while retaining its occurrence ID.

| Before | After |
|---|---|
| Object 2 feeds 3 | Object 2 feeds 4 |

## Follow the Rust call

From the tutorial checkout run `cargo run --locked -p knotrail --example recipes --all-features`. Find this excerpt in [the full Rust example](../../examples/recipes.rs).

```rust
build[2][0] = ((4, 4), 1.);
```

For the ordered1 snapshot equivalent follow the [CLI journal walkthrough](../cli.md). It uses the twelve-node fixture and a separate storage profile.

## In Workbench

Use **Power grid → Repoint** on slot 1 of Generator 1. Choose 5 and compare the old revision. The build recipe also checks missing targets in Rust.

## Cost and limits

One in-memory slot changes. Missing target 4 causes the recipe to refuse until insertion.

[Return to the grid](README.md) · [Cookbook](../cookbook.md)
