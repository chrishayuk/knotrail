#!/bin/sh
set -eu
unset PYTHONOPTIMIZE
cd "$(dirname "$0")"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$(mktemp -d)}"
work="${WORK:-$(mktemp -d)}"
echo "Cold snapshots and full decision receipts in $work"
cargo +1.88.0 build --offline --locked --release --manifest-path ../derive/Cargo.toml --bin transform --bin remap --bin authority
cargo +1.88.0 test --offline --locked --release --manifest-path ../derive/Cargo.toml --bin transform
python3 -B check.py "$CARGO_TARGET_DIR/release/transform" "$work" > "$work/summary.json"
python3 -B extension.py "$CARGO_TARGET_DIR/release" "$work" > "$work/extension.json"
for file in results/*.json; do
    cmp "$file" "$work/${file##*/}"
done
(cd "$work" && shasum -a 256 offers.jsonl outcomes.jsonl) | cmp - results/development.sha256
echo "All retained results reproduced."
