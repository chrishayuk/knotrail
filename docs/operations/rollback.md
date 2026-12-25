# Rollback

[Operations](README.md) · Substitute · Experimental branch · engine/substitution at 99aeb5f

Restore a prior choice only if the expected head still matches.

| Before | After |
|---|---|
| Concurrent edit | Stale undo refused |

## Follow the Rust call

In a separate checkout of that commit, run `cargo run --example substitute --all-features`. This excerpt comes from `examples/substitute.rs`. The branch is outside the grid checks.

```rust
assert!(rollback(&mut repo, "main", root, next.pin()).is_err());
```

## In Workbench

Workbench has no substitution command. Compare the spreadsheet outputs by hand. For inputs 0, 7 and −4 the reference doubles each input. A pass-through formula agrees only at zero.

## Cost and limits

Check the head before changing it. A blind undo could destroy another writer’s accepted edit.

[Return to the grid](README.md) · [Cookbook](../cookbook.md)
