# Select

[Operations](README.md) · Substitute · Experimental · ordered2 and compute

Find the occurrences that a replacement may change.

| Before | After |
|---|---|
| Results and inputs known | Cells 3 and 4 lie between them |

## Follow the Rust call

From the tutorial checkout run `cargo run --locked -p knotrail --example substitute --all-features`. Find this excerpt in [the full Rust example](../../examples/substitute.rs).

```rust
let region = between(&graph, [REDUCED], &[AMOUNT, DISCOUNT].into()).map_err(text)?;
```

## In Workbench

In a live graph (**⇧⌘L**), **Try Another Plan…** runs a plan on the history so far and lists what would change. It keeps no receipt. The example prints the verdict of each trial and the first tick at which two versions differ. See [replacing part of a graph](../substitution.md).

## Cost and limits

The walk opens every row of the region. A dependency kept in application code does not show up in it.

[Return to the grid](README.md) · [Cookbook](../cookbook.md)
