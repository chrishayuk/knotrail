# Cache

[Operations](README.md) · Optimise · Experimental · ordered2 and compute

Recognise a previous computation under the same execution contract.

| Before | After |
|---|---|
| Stored result | Six recalls |

## Follow the Rust call

From the tutorial checkout run `cargo run --locked -p knotrail --example incremental --all-features`. Find this excerpt in [the full Rust example](../../examples/incremental.rs).

```rust
value.to_bits().to_le_bytes().to_vec()
```

## In Workbench

Choose **Learn → Grid operations → Reopen** (step 5). Select a node to inspect its declared inputs and outcome. This replays the example without editing your open file.

## Cost and limits

Identity must distinguish every observable difference. The example saves eight bytes per scalar before metadata. A mismatched codec must refuse.

[Return to the grid](README.md) · [Cookbook](../cookbook.md)
