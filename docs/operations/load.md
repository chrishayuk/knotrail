# Load

[Operations](README.md) · Persist · Experimental · ordered2 and compute

Bring a complete graph in as the first commit of a repository.

| Before | After |
|---|---|
| Eight input uses | Five visible lines in a commit of their own |

## Follow the Rust call

From the tutorial checkout run `cargo run --locked -p knotrail --example incremental --all-features`. Find this excerpt in [the full Rust example](../../examples/incremental.rs).

```rust
let view = load(&Store::new(), graph.commit(), rows.into_iter().map(Ok))?;
```

To do this from the command line follow the [CLI walkthrough](../cli.md). It uses the twelve-node grid.

## In Workbench

Choose **Learn → Grid operations → Run computation** (step 1). Select a node to inspect its declared inputs and outcome. This replays the example without editing your open file.

## Cost and limits

Rows come in ascending order of ID and are stored as they arrive. The commit names what it was made from, and a history check cannot make it again without that. The view omits three delayed reads.

[Return to the grid](README.md) · [Cookbook](../cookbook.md)
