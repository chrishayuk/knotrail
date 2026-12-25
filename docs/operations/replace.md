# Replace

[Operations](README.md) · Substitute · Experimental branch · engine/substitution at 99aeb5f

Try an alternative formula in a candidate revision.

| Before | After |
|---|---|
| Old formula | Candidate staged |

## Follow the Rust call

In a separate checkout of that commit, run `cargo run --example substitute --all-features`. This excerpt comes from `examples/substitute.rs`. The branch is outside the grid checks.

```rust
&[node(2, "Twice")],
```

## In Workbench

Workbench has no substitution command. Compare the spreadsheet outputs by hand. For inputs 0, 7 and −4 the reference doubles each input. A pass-through formula agrees only at zero.

## Cost and limits

Building the candidate adds work. Failure must leave the published formula usable.

[Return to the grid](README.md) · [Cookbook](../cookbook.md)
