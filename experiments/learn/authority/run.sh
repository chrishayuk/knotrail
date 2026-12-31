#!/bin/sh
# Arguments are an existing transition executable and directory of cold INVENT-007 results.
set -eu
cd "$(dirname "$0")"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$(mktemp -d)}"
scratch="$(mktemp -d)"
cargo +1.88.0 build --offline --release --locked
cargo +1.88.0 test --offline --release --locked
bin="$CARGO_TARGET_DIR/release"
python3 panels.py "$bin/panels" > "$scratch/panels.json"
"$bin/family" > "$scratch/family.json"
mkdir "$scratch/reviewed"
python3 hierarchy.py "$bin/learn-authority-audit" "$1" "$2" "$scratch/reviewed" > "$scratch/hierarchy.json" 2> "$scratch/timing.json" || { cat "$scratch/timing.json"; exit 1; }
for name in hierarchy panels family; do cmp "results/$name.json" "$scratch/$name.json"; done
echo "Replay matched. Reviewed private graphs and new timing data in $scratch"
