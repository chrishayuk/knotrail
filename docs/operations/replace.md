# Replace

[Operations](README.md) · Substitute · Experimental · ordered2 and compute

Put one cell in the place of two, but only with evidence.

| Before | After |
|---|---|
| Two cells | One cell and a receipt |

## Follow the Rust call

From the tutorial checkout run `cargo run --locked -p knotrail --example substitute --all-features`. Find this excerpt in [the full Rust example](../../examples/substitute.rs).

```rust
let good = substitute(repository, MAIN, proposal(&shorter), &few).map_err(text)?;
```

## In Workbench

In a live graph (**⇧⌘L**), **Try Another Plan…** runs a plan on the history so far and lists what would change. It keeps no receipt. The example prints the verdict of each trial and the first tick at which two versions differ. See [replacing part of a graph](../substitution.md).

## Cost and limits

Both versions run on the same observations. A rejected one leaves the branch as it was.

[Return to the grid](README.md) · [Cookbook](../cookbook.md)
