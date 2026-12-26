# Rollback

[Operations](README.md) · Substitute · Experimental · ordered2 and compute

Take a replacement back and keep the work done since.

| Before | After |
|---|---|
| Replacement and a later change | Old cells and the later change |

## Follow the Rust call

From the tutorial checkout run `cargo run --locked -p knotrail --example substitute --all-features`. Find this excerpt in [the full Rust example](../../examples/substitute.rs).

```rust
let Merged::Clean(back) = revert(&store, tip, accepted, HISTORY).map_err(text)? else {
```

## In Workbench

In a live graph (**⇧⌘L**), **Try Another Plan…** runs a plan on the history so far and lists what would change. It keeps no receipt. The example prints the verdict of each trial and the first tick at which two versions differ. See [replacing part of a graph](../substitution.md).

## Cost and limits

A later change to the same row is a conflict and is never overwritten. The history keeps every commit.

[Return to the grid](README.md) · [Cookbook](../cookbook.md)
