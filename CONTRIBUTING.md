# Contributing

Run `scripts/check.sh` with stable Rust, Python 3 and a C compiler. Keep the default library dependency-free and domain-neutral. Add features at a real consumer boundary. Keep UI presentation separate from the Rust query and execution semantics.

For a traversal change, supply an independent expected order and an adversarial case such as duplicate uses, cancellation or a one-short budget. For storage, include malformed input with a recomputed digest, a valid historical read and a failed publication. Document additions to the [contract](docs/README.md), resource costs and compatibility limits. Examples must run in CI.

Describe the previous implementation, what can be removed, the conformance gate and remaining gaps. Never claim equivalence from final values alone. Do not include private model data, credentials, local captures or build products.
