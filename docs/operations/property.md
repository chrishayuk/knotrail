# Property

[Operations](README.md) · Create · Experimental · ordered2 and compute

Store a fact with its units.

| Before | After |
|---|---|
| Town supplies 129.6 | Snapshot stores 1296 |

## Follow the Rust call

From the tutorial checkout run `cargo run --locked -p knotrail --example incremental --all-features`. Find this excerpt in [the full Rust example](../../examples/incremental.rs).

```rust
let value = (*session.value(0, id).unwrap() * 10.).round() as i64;
```

## In Workbench

Choose **Learn → Grid operations → Run computation** (step 1). Select a node to inspect its declared inputs and outcome. This replays the example without editing your open file.

## Cost and limits

The inspection value uses one integer in tenths. Rounding loses precision, so never resume computation from this projection.

[Return to the grid](README.md) · [Cookbook](../cookbook.md)
