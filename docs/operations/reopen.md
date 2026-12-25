# Reopen

[Operations](README.md) · Persist · Experimental · ordered2 and compute

Open the saved session in a fresh process and request Town again.

| Before | After |
|---|---|
| Process closed | Town 92.7 |

## Follow the Rust call

From the tutorial checkout run `cargo run --locked -p knotrail --example incremental --all-features`. Find this excerpt in [the full Rust example](../../examples/incremental.rs).

```rust
let archive = Archive::open(&dir.join("results"), Bits, 1 << 20)?;
```

## In Workbench

Choose **Learn → Grid operations → Reopen** (step 5). Select a node to inspect its declared inputs and outcome. This replays the example without editing your open file.

## Cost and limits

Six results are recalled with zero operation calls. Reading and checking the archive still costs time.

[Return to the grid](README.md) · [Cookbook](../cookbook.md)
