# Wake

[Operations](README.md) · Wait · Experimental · ordered2 and compute

Complete everything that waited for one arrival.

| Before | After |
|---|---|
| Two operations wait | Approval 1 and payment 30 |

## Follow the Rust call

From the tutorial checkout run `cargo run --locked -p knotrail --example approvals --all-features`. Find this excerpt in [the full Rust example](../../examples/approvals.rs).

```rust
order.observe(&graph, [(grace, YES)])?;
```

## Try the CLI

```bash
knotrail live demo shop
knotrail live observe shop ada=1 delivery=10 backup=4
knotrail live observe shop price=2.5
knotrail live observe shop grace=1
```

The [walkthrough](../cli.md#run-a-graph-that-waits-and-changes) says what to look for after each step.

## In Workbench

Choose **Learn → Waiting and changing → Grace approves** (step 3). Select an operation to see what it reads and what it waits for. This replays the CLI session without editing your open file.

## Cost and limits

Cost follows the chain that wakes. Nobody asks again and there is no list of sleepers to keep correct.

[Return to the grid](README.md) · [Cookbook](../cookbook.md)
