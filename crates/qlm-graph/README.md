# qlm-graph

An independently buildable Rust library for deterministic ordered traversal. A caller supplies a pinned row provider and an observer. The same public function powers QLM working graph walks and the non-language circuit example. No tokenizer, model, learning policy or QLM dependency is required.

Run `cargo test --manifest-path crates/qlm-graph/Cargo.toml` and `cargo run -p qlm-graph --example circuit`. The API is a review candidate and publication is disabled. See [the graph contract](../../docs/graph-engine/README.md) in the QLM source tree.
