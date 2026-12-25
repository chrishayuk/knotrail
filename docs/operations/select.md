# Select

[Operations](README.md) · Substitute · Experimental branch · engine/substitution at 99aeb5f

Define which occurrences a candidate may replace.

| Before | After |
|---|---|
| Sheet graph | Region contains 2 |

## Follow the Rust call

In a separate checkout of that commit, run `cargo run --example substitute --all-features`. This excerpt comes from `examples/substitute.rs`. The branch is outside the grid checks.

```rust
let region = BTreeSet::from([2]);
```

## In Workbench

Workbench has no substitution command. Compare the spreadsheet outputs by hand. For inputs 0, 7 and −4 the reference doubles each input. A pass-through formula agrees only at zero.

## Cost and limits

Inspect every crossing dependency. Omitting an external reader makes a local comparison insufficient.

[Return to the grid](README.md) · [Cookbook](../cookbook.md)
