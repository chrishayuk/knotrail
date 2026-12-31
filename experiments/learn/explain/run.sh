#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")"
export LEAN=${LEAN:-$HOME/.elan/toolchains/leanprover--lean4---v4.37.1/bin/lean}
export CARGO_TARGET_DIR=${CARGO_TARGET_DIR:-$(mktemp -d)}
shasum -a 256 -c frozen.sha256
"$LEAN" --version
cargo +1.88.0 build --locked --offline --release
python3 -B -m unittest test_explain
python3 -B run.py
