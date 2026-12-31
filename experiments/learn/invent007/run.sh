#!/bin/sh
set -eu
unset PYTHONOPTIMIZE
cd "$(dirname "$0")"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$(mktemp -d)}"
work="${WORK:-$(mktemp -d)}"
echo "Native snapshots in $work"
cargo +1.88.0 build --manifest-path ../derive/Cargo.toml --release --locked --offline --bin transition
cargo +1.88.0 test --manifest-path ../derive/Cargo.toml --release --locked --offline --bin transition
for pair in fixed:14 adaptive:1 extend:1 wide:1 fixed:1; do
    name="${pair%:*}"
    budget="${pair#*:}"
    path="$work/$name-$budget"
    python3 -B check.py "$CARGO_TARGET_DIR/release/transition" "$path" "$name" "$budget" > "$path.json"
done
python3 -B compare.py "$work" > "$work/summary.json"
for result in results/*.json; do cmp "$result" "$work/${result##*/}"; done
