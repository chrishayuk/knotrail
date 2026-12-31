#!/bin/sh
set -eu
cd "$(dirname "$0")"
(cd ../../.. && shasum -a 256 -c experiments/learn/control/alpha.sha256)
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$PWD/target}"
cargo +1.88.0 test --offline --locked --release
cargo +1.88.0 build --offline --locked --release
bin="$CARGO_TARGET_DIR/release"
dir=$(mktemp -d)
echo "Outputs $dir"
if [ "$#" -gt 0 ]; then
 cp "$1" "$dir/source.db"
 "$bin/extract" "$dir/source.db" >"$dir/source.json"
 cmp original.json "$dir/source.json"
fi
python3 -B run.py "$bin/learn-invent-control" "$dir/study"
for f in fit test structure redirect; do cmp "$f.json" "$dir/study/$f.json"; done
python3 -B oracle.py >"$dir/oracle.json"
cmp oracle.json "$dir/oracle.json"
python3 -B repeat.py "$bin/learn-invent-control" "$dir/study" >"$dir/repeat.json"
cmp repeat.json "$dir/repeat.json"
python3 -B verify.py
if [ "${MEASURE:-0}" = 1 ]; then python3 -B scale.py "$bin/scale" >"$dir/scale.json"; fi
