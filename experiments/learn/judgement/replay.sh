#!/bin/sh
set -eu
cd "$(dirname "$0")"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$PWD/target}"
out=$(mktemp -d)
echo "Fresh receipts in $out"
(cd ../../.. && shasum -a 256 -c experiments/learn/control/alpha.sha256)
cargo +1.88.0 test --offline --locked --release
cargo +1.88.0 build --offline --locked --release
exe=$CARGO_TARGET_DIR/release/learn-judgement
python3 -B run.py "$exe" "$out/primary"
for name in train held shift panel; do cmp "evidence/$name.json" "$out/primary/$name.json";done
python3 -B verify.py "$out/primary" "$exe"
python3 -B run.py "$exe" "$out/additional" more
python3 -B score.py "$out/primary" "$out/additional" >"$out/report.json"
cmp report.json "$out/report.json"
echo 'All decisions, pins and scorer results reproduced'
