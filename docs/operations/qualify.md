# Qualify

[Operations](README.md) · Substitute · Experimental · ordered2 and compute

Repeat a recorded trial when something new turns up.

| Before | After |
|---|---|
| Accepted without a discount | Rejected with one |

## Follow the Rust call

From the tutorial checkout run `cargo run --locked -p knotrail --example substitute --all-features`. Find this excerpt in [the full Rust example](../../examples/substitute.rs).

```rust
let again = requalify(&mut store, receipt, &more).map_err(text)?;
```

## In Workbench

In a live graph (**⇧⌘L**), **Try Another Plan…** runs a plan on the history so far and lists what would change. It keeps no receipt. The example prints the verdict of each trial and the first tick at which two versions differ. See [replacing part of a graph](../substitution.md).

## Cost and limits

Agreement covers the observations that were tried. Repeating the trial runs both versions again.

[Return to the grid](README.md) · [Cookbook](../cookbook.md)
