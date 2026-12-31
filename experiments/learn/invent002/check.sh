#!/bin/sh
set -eu
unset PYTHONOPTIMIZE
cd "$(dirname "$0")"
out=$(mktemp -d "${TMPDIR:-/tmp}/learn-002.XXXXXXXX")
echo "Comparison files in $out"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$out/target}"
export BIN="$CARGO_TARGET_DIR/release"
cargo +1.88.0 build --locked --offline --manifest-path ../derive/Cargo.toml --release --bins
python3 -B regression.py >"$out/transition.json"
cmp "$out/transition.json" results/transition.json
python3 -B demo.py >"$out/index.html"
cmp "$out/index.html" site/index.html
cd ../increment
for name in evaluate contrast continuation relate; do
    golden=$name
    if [ "$name" = evaluate ]; then golden=comparison; fi
    python3 -B "$name.py" >"$out/$golden.json"
    cmp "$out/$golden.json" "results/$golden.json"
done
echo 'INVENT-002 and incremental diagnostics replayed'
