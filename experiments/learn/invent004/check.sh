#!/bin/sh
set -eu
unset PYTHONOPTIMIZE
cd "$(dirname "$0")"
out=$(mktemp -d "${TMPDIR:-/tmp}/learn-invent4.XXXXXX")
echo "Cold repositories and evidence in $out"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$out/target}"
cargo +1.88.0 build --offline --locked --release --bin transition --bin invent --manifest-path ../derive/Cargo.toml
# Separate roots. The discovery worker never sees the promotion library.
mkdir "$out/empty" "$out/bank"
python3 -B joint.py "$out/empty"
python3 -B recover.py "$out/empty"
python3 -B library.py "$out/bank" >"$out/bank/library.json"
python3 -B freeze.py "$out/bank"
python3 -B score.py "$out/bank" >"$out/totals"
python3 -B sweep.py "$out/bank"
for f in "$out"/empty/*.json "$out"/bank/*.json; do
    cmp "$f" "results/$(basename "$f")"
done
(cd ../invent002 && BIN="$CARGO_TARGET_DIR/release" python3 -B regression.py >"$out/previous.json" && cmp "$out/previous.json" results/transition.json)
echo "INVENT-002, INVENT-003 and INVENT-004 results match"
