# Restore

[Operations](README.md) · Version · Experimental · ordered2 and compute

Return a session to the initial graph and preserve both later edits.

| Before | After |
|---|---|
| Merged 141.8 | Original 129.6 |

## Follow the Rust call

From the tutorial checkout run `cargo run --locked -p knotrail --example incremental --all-features`. Find this excerpt in [the full Rust example](../../examples/incremental.rs).

```rust
let old = Graph::open(&store, first)?;
```

For the ordered1 snapshot equivalent follow the [CLI journal walkthrough](../cli.md). It uses the twelve-node fixture and a separate storage profile.

## In Workbench

Choose **Learn → Grid operations → Restore original** (step 10). Select a node to inspect its declared inputs and outcome. This replays the example without editing your open file.

## Cost and limits

This warm return needs zero new runs. The latest branch head still points to the merge. A missing revision prevents opening.

[Return to the grid](README.md) · [Cookbook](../cookbook.md)
