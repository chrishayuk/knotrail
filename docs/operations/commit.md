# Commit

[Operations](README.md) · Persist · Experimental · ordered2 and compute

Prepare a child revision before advancing a branch.

| Before | After |
|---|---|
| Root pinned | Child prepared |

## Follow the Rust call

From the tutorial checkout run `cargo run --locked -p knotrail --example incremental --all-features`. Find this excerpt in [the full Rust example](../../examples/incremental.rs).

```rust
let second = commit(&store, &[first], &[stronger])?;
```

For the ordered1 snapshot equivalent follow the [CLI journal walkthrough](../cli.md). It uses the twelve-node fixture and a separate storage profile.

## In Workbench

Choose **Learn → Grid operations → Change a weight** (step 2). Select a node to inspect its declared inputs and outcome. This replays the example without editing your open file.

## Cost and limits

Parent and edits must validate. Preparation alone cannot advance a head and a stale publication must fail.

[Return to the grid](README.md) · [Cookbook](../cookbook.md)
