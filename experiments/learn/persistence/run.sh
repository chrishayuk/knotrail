#!/bin/sh
set -eu
unset PYTHONOPTIMIZE
cd "$(dirname "$0")"
work="$(mktemp -d)"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$work/target}"
cargo +1.88.0 build --offline --release --locked
worker="$CARGO_TARGET_DIR/release/learn-persistence"
python3 -B smoke.py "$worker"
python3 -B study.py "$worker" > "$work/result.json"
cmp result.json "$work/result.json"
python3 -B recall.py "$worker" > "$work/recall.json"
cmp recall.json "$work/recall.json"
echo "Paired decisions and totals reproduced"
if [ "$#" -gt 0 ]; then
    python3 -B bridge.py "$worker" "$1" > "$work/bridge.json"
    cmp bridge.json "$work/bridge.json"
    echo "INVENT cold receipts reproduced"
fi
