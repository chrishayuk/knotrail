# Verify

[Operations](README.md) · Persist · Experimental · ordered2 and compute

Check stored data before trusting graph reads.

| Before | After |
|---|---|
| Bytes on disk | Checked store |

## Follow the Rust call

From the tutorial checkout run `cargo run --locked -p knotrail --example incremental --all-features`. Find this excerpt in [the full Rust example](../../examples/incremental.rs).

```rust
let mut store = repo.load(Verify::Now)?;
```

To do this from the command line follow the [CLI walkthrough](../cli.md). It uses the twelve-node grid.

## In Workbench

Choose **Learn → Grid operations → Reopen** (step 5). Select a node to inspect its declared inputs and outcome. This replays the example without editing your open file.

## Cost and limits

Immediate verification adds admission work. A valid older revision can still be the wrong one. Check the expected root separately.

[Return to the grid](README.md) · [Cookbook](../cookbook.md)
