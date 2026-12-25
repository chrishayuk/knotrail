# Learn

[Operations](README.md) · Evolve · Experimental · ordered2 and compute

Let an operation add a connection that nobody typed in.

| Before | After |
|---|---|
| Stock reads delivery | Stock also reads backup |

## Follow the Rust call

From the tutorial checkout run `cargo run --locked -p knotrail --example supply_chain --all-features`. Find this excerpt in [the full Rust example](../../examples/supply_chain.rs).

```rust
let insert = |edge| Edit::InsertEdge(at(product, STOCK), 0, edge);
```

## Try the CLI

```bash
knotrail live demo shop
knotrail live observe shop ada=1 delivery=10 backup=4
knotrail live observe shop price=2.5
knotrail live observe shop grace=1
knotrail live withdraw shop 2 grace
knotrail live observe shop edsger=1
knotrail live observe shop delivery=3
knotrail live observe shop
```

The [walkthrough](../cli.md#run-a-graph-that-waits-and-changes) says what to look for after each step.

## In Workbench

Choose **Learn → Waiting and changing → The graph has changed** (step 7). Select an operation to see what it reads and what it waits for. This replays the CLI session without editing your open file.

## Cost and limits

An edit applies from the next tick, so the tick that proposed it never changes. A proposal that does not fit refuses the whole step.

[Return to the grid](README.md) · [Cookbook](../cookbook.md)
