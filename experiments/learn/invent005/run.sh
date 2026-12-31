#!/bin/sh
set -eu
unset PYTHONOPTIMIZE
cd "$(dirname "$0")"
out=$(mktemp -d "${TMPDIR:-/tmp}/learn5.XXXXXXXX")
echo "Native models and measured receipts under $out"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$out/target}"
cargo +1.88.0 build --release --locked --offline --manifest-path ../derive/Cargo.toml --bin transition
for mode in reuse fixed inline study single; do
 python3 -B check.py "$CARGO_TARGET_DIR/release/transition" "$out/$mode" "$mode"
done
python3 -B compare.py "$out"
python3 -B contrast.py "$CARGO_TARGET_DIR/release/transition" "$out" > "$out/contrast.json"
cmp results/contrast.json "$out/contrast.json"
