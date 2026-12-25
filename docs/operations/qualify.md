# Qualify

[Operations](README.md) · Substitute · Experimental branch · engine/substitution at 99aeb5f

Check both formulas under the consumer’s acceptance rule.

| Before | After |
|---|---|
| Agreement at zero | Try another input |

## Follow the Rust call

In a separate checkout of that commit, run `cargo run --example substitute --all-features`. This excerpt comes from `examples/substitute.rs`. The branch is outside the grid checks.

```rust
assert_eq!(bad.after.values, [0, 7, -4]);
```

## In Workbench

Workbench has no substitution command. Compare the spreadsheet outputs by hand. For inputs 0, 7 and −4 the reference doubles each input. A pass-through formula agrees only at zero.

## Cost and limits

Testing n inputs requires evaluating both alternatives. Agreement on a finite panel leaves later divergence possible.

[Return to the grid](README.md) · [Cookbook](../cookbook.md)
