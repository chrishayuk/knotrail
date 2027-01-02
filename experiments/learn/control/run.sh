#!/bin/sh
set -eu
cd "$(dirname "$0")"
unset PYTHONOPTIMIZE
work="$(mktemp -d)"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$work/target}"
(cd ../../.. && shasum -a 256 -c experiments/learn/control/alpha.sha256)
cargo +1.88.0 test --offline --release --locked --manifest-path ../../../crates/knotrail-learn/Cargo.toml
cargo +1.88.0 test --offline --release --locked
cargo +1.88.0 build --offline --release --locked
bin="$CARGO_TARGET_DIR/release/learn-control"
python3 -B campaign.py "$bin" > "$work/result.json"
cmp result.json "$work/result.json"
python3 -B follow.py "$bin" > "$work/follow.json"
cmp follow.json "$work/follow.json"
python3 -B verify.py "$bin"
echo "Baseline, conditional policies, sibling checks and published receipt projections reproduced"
