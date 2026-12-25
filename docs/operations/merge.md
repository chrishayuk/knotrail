# Merge

[Operations](README.md) · Version · Experimental · ordered2 and compute

Combine independent changes made from the same parent.

| Before | After |
|---|---|
| East and West edits | Town 141.8 |

## Follow the Rust call

From the tutorial checkout run `cargo run --locked -p knotrail --example incremental --all-features`. Find this excerpt in [the full Rust example](../../examples/incremental.rs).

```rust
let Merged::Clean(both) = merge(&store, west, second, 1 << 20)? else {
```

## In Workbench

Choose **Learn → Grid operations → Merge edits** (step 9). Select a node to inspect its declared inputs and outcome. This replays the example without editing your open file.

## Cost and limits

The merge must check for conflicts. One Town run measures subsequent execution only. Never publish an unresolved merge.

[Return to the grid](README.md) · [Cookbook](../cookbook.md)
