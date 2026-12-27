# Snapshot

[Operations](README.md) · Persist · Experimental · ordered2 and compute

Freeze supply directions for offline inspection.

| Before | After |
|---|---|
| Eight input uses | Five visible lines |

## Follow the Rust call

From the tutorial checkout run `cargo run --locked -p knotrail --example incremental --all-features`. Find this excerpt in [the full Rust example](../../examples/incremental.rs).

```rust
let bytes = encode(&rows, [0; 32], 1 << 20)?;
```

To do this from the command line follow the [CLI walkthrough](../cli.md). It uses the twelve-node grid.

## In Workbench

Choose **Learn → Grid operations → Run computation** (step 1). Select a node to inspect its declared inputs and outcome. This replays the example without editing your open file.

## Cost and limits

Encoding visits all rows. The one MiB bound applies to this example. The projection omits three delayed reads.

[Return to the grid](README.md) · [Cookbook](../cookbook.md)
