# Audit

[Operations](README.md) · Inspect · Experimental · ordered2 and compute

Tell a reader that needs an answer from one that needs the reason for it.

| Before | After |
|---|---|
| 3 + 4 = 7 | 4 + 3 = 7, and only the audit runs |

## Follow the Rust call

From the tutorial checkout run `cargo run --locked -p knotrail --example audit --all-features`. Find this excerpt in [the full Rust example](../../examples/audit.rs).

```rust
READS => Dependence::Value,
```

## Try the CLI

```bash
knotrail live start sales cli/plans/audit.json
knotrail live observe sales left=3 right=4
knotrail live revise sales cli/plans/audit-swapped.json
```

The [walkthrough](../cli.md#change-the-computation-and-not-the-answer) says what to look for after each step.

## In Workbench

Choose **Learn → Same answer, different reason → Swap the operands** (step 2). Select an operation to see what it reads and what it waits for. This replays the CLI session without editing your open file.

## Cost and limits

Every operation behind the change is still looked at. The rule that a value alone is enough comes from the consumer, and the engine cannot check it.

[Return to the grid](README.md) · [Cookbook](../cookbook.md)
