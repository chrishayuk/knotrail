# Wait

[Operations](README.md) · Wait · Experimental · ordered2 and compute

Keep an operation open until what it needs arrives.

| Before | After |
|---|---|
| Payment has no price | Payment names what is missing |

## Follow the Rust call

From the tutorial checkout run `cargo run --locked -p knotrail --example approvals --all-features`. Find this excerpt in [the full Rust example](../../examples/approvals.rs).

```rust
FACT if call.observed.is_none() && arrived == 0 => vec![Wait::Observation],
```

## Try the CLI

```bash
knotrail live demo shop
knotrail live observe shop ada=1 delivery=10 backup=4
```

The [walkthrough](../cli.md#run-a-graph-that-waits-and-changes) says what to look for after each step.

## In Workbench

Choose **Learn → Waiting and changing → Ada approves** (step 1). Select an operation to see what it reads and what it waits for. This replays the CLI session without editing your open file.

## Cost and limits

Waiting is a result with a cause, not an error and not zero. A tick without news examines nothing that waits.

[Return to the grid](README.md) · [Cookbook](../cookbook.md)
