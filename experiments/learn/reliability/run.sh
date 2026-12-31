#!/bin/sh
set -eu
cd "$(dirname "$0")"
unset PYTHONOPTIMIZE
run=$(mktemp -d)
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$run/target}"
cargo +1.88.0 build --release --locked --offline --manifest-path ../persistence/Cargo.toml
cargo +1.88.0 test --release --locked --offline
cargo +1.88.0 build --release --locked --offline
bin="$CARGO_TARGET_DIR/release/learn-reliability"
python3 -B campaign.py "$bin" "$CARGO_TARGET_DIR/release/learn-persistence" > "$run/expanded.json"
cmp "$run/expanded.json" expanded.json
python3 -B verify.py "$bin" "$run/traces.json"
cmp "$run/traces.json" traces.json
python3 -B regression.py
if [ "$#" -gt 0 ]; then
  python3 -B extract.py "$1" > "$run/lexical.json"
  cmp "$run/lexical.json" fixtures/lexical.json
fi
echo "Reproduction passed"
