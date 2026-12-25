# Edge

[Operations](README.md) · Create · Experimental · ordered2 and compute

Connect two occurrences without losing the reason for the connection.

| Before | After |
|---|---|
| Town needs East | Use 6 reads East at 0.8 |

## Follow the Rust call

From the tutorial checkout run `cargo run --locked -p knotrail --example incremental --all-features`. Find this excerpt in [the full Rust example](../../examples/incremental.rs).

```rust
line(TOWN_FROM_EAST, EAST, 0.8, FEEDS)?,
```

## In Workbench

Choose **Learn → Grid operations → Run computation** (step 1). Select a node to inspect its declared inputs and outcome. This replays the example without editing your open file.

## Cost and limits

One entry occupies one ordered slot. Preserve another connection even when both endpoints match.

[Return to the grid](README.md) · [Cookbook](../cookbook.md)
