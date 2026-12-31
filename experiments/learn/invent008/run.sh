#!/bin/sh
set -eu
unset PYTHONOPTIMIZE
cd "$(dirname "$0")"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$(mktemp -d)}"
work="${WORK:-$(mktemp -d)}"
echo "Private snapshots in $work"
cargo +1.88.0 build --manifest-path ../derive/Cargo.toml --release --locked --offline --bin transition
cargo +1.88.0 test --manifest-path ../derive/Cargo.toml --release --locked --offline --bin transition
binary="$CARGO_TARGET_DIR/release/transition"
for arm in main fresh split loops sets setsnofeedback setsfresh; do
    python3 -B check.py "$binary" "$work/$arm" "$arm" > "$work/$arm.json"
done
python3 -B compare.py "$work" > "$work/summary.json"
python3 -B transfer.py "$binary" "$work" > "$work/transfer.json"
for result in results/*.json; do
    cmp "$result" "$work/${result##*/}"
done
