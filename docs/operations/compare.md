# Compare

[Operations](README.md) · Inspect · Experimental · ordered2 and compute

Test whether returning to an old graph changed its published history.

| Before | After |
|---|---|
| Original reopened | Merge still head |

## Follow the Rust call

From the tutorial checkout run `cargo run --locked -p knotrail --example incremental --all-features`. Find this excerpt in [the full Rust example](../../examples/incremental.rs).

```rust
assert_eq!(repo.head(MAIN)?, Some(both));
```

## In Workbench

Choose **Learn → Grid operations → Restore original** (step 10). Select a node to inspect its declared inputs and outcome. This replays the example without editing your open file.

## Cost and limits

A head lookup confirms the branch pointer only. Compare result bits and future responses separately.

[Return to the grid](README.md) · [Cookbook](../cookbook.md)
