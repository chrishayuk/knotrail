#!/bin/sh
set -eu
cd "$(dirname "$0")"
scratch="$(mktemp -d)"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$scratch/target}"
cargo +1.88.0 build --offline --release --locked
python3 -B run.py "$CARGO_TARGET_DIR/release/learn-history-scale" "$scratch/mixed" > "$scratch/qualifications"
python3 -B verify.py "$scratch/qualifications" "$scratch/mixed"
echo "Host timings in $scratch"
