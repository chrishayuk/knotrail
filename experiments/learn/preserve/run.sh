#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")"
export CARGO_TARGET_DIR=${CARGO_TARGET_DIR:-$(mktemp -d)}
cargo +1.88.0 build --release --offline --locked --manifest-path ../preservation/Cargo.toml --bin learn-preservation
cargo +1.88.0 test --release --offline --locked
cargo +1.88.0 build --release --offline --locked
python3 -B -m unittest test_preserve
python3 -B run.py
