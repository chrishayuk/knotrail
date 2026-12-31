#!/bin/sh
set -eu
cd "$(dirname "$0")"
out=$(mktemp -d "${TMPDIR:-/tmp}/learn-vocabulary.XXXXXXXX")
echo "Writing synthetic evidence to $out"
cargo +1.88.0 test --release --locked --offline --bin vocabulary
for phase in dev confirm; do
    python3 -B vocabulary.py "$phase" --rows "$out/$phase.rows.json" > "$out/$phase.json"
    cmp "$out/$phase.json" "reports/vocabulary/$phase.json"
done
