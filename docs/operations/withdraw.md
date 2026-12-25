# Withdraw

[Operations](README.md) · Wait · Experimental · ordered2 and compute

Let an observation stop counting without erasing it.

| Before | After |
|---|---|
| Payment 30 | Payment waits again |

## Follow the Rust call

From the tutorial checkout run `cargo run --locked -p knotrail --example approvals --all-features`. Find this excerpt in [the full Rust example](../../examples/approvals.rs).

```rust
order.withdraw(&graph, agreed, grace)?;
```

## Try the CLI

```bash
knotrail live demo shop
knotrail live observe shop ada=1 delivery=10 backup=4
knotrail live observe shop price=2.5
knotrail live observe shop grace=1
knotrail live withdraw shop 2 grace
```

The [walkthrough](../cli.md#run-a-graph-that-waits-and-changes) says what to look for after each step.

## In Workbench

Choose **Learn → Waiting and changing → Grace withdraws** (step 4). Select an operation to see what it reads and what it waits for. This replays the CLI session without editing your open file.

## Cost and limits

Withdrawal reaches later ticks that relied on the value. The record stays and can be reinstated.

[Return to the grid](README.md) · [Cookbook](../cookbook.md)
