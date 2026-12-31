#!/bin/sh
set -eu
unset PYTHONOPTIMIZE
cd "$(dirname "$0")"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$(mktemp -d)}"
work="${WORK:-$(mktemp -d)}"
echo "Cold graphs and full decision receipts in $work"
cargo +1.88.0 build --offline --locked --release --manifest-path ../derive/Cargo.toml --bin dynamic
cargo +1.88.0 test --offline --locked --release --manifest-path ../derive/Cargo.toml --bin dynamic
python3 -B check.py "$CARGO_TARGET_DIR/release/dynamic" "$work" > "$work/summary.json"
for file in results/*.json; do
    cmp "$file" "$work/${file##*/}"
done
echo "All retained results reproduced. Local microsecond clocks in $work/timings.json"
