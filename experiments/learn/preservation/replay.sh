#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$PWD/target}"
base=${1:-../../../judgement.db}
d=$(mktemp -d)
echo "Fresh receipts in $d"
cp "$base" "$d/graph.db"
cargo +1.88.0 test --release --offline --locked
cargo +1.88.0 build --release --offline --locked
bin=$CARGO_TARGET_DIR/release
python3 -B generate.py panel | "$bin/learn-preservation" panel >"$d/panels.jsonl"
python3 -B generate.py recover | "$bin/learn-preservation" recover "$d/graph.db" >"$d/recover.json"
"$bin/learn-preservation" cold "$d/graph.db" >"$d/cold.json"
python3 -B diagnose.py "$d" "$bin/challenge"
for f in cold recover picks; do cmp "$d/$f.json" "evidence/$f.json"; done
test "$(shasum -a 256 "$d/panels.jsonl" | awk '{print $1}')" = "$(cat evidence/panel.sha256)"
python3 -B score.py "$d" >"$d/report.json"
cmp report.json "$d/report.json"
cmp evidence/examples.json "$d/examples.json"
"$bin/states" write "$d/states.db" < "$d/examples.json"
"$bin/states" cold "$d/states.db" >"$d/states.txt"
cmp evidence/states.txt "$d/states.txt"
echo "Panels, decisions, cold reads, audit and status history matched."
