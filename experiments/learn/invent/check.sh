#!/bin/sh
set -eu
unset PYTHONOPTIMIZE
cd "$(dirname "$0")"
out=$(mktemp -d "${TMPDIR:-/tmp}/learn-invent.XXXXXXXX")
echo "Experimental results in $out"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$out/target}"
export BIN="$CARGO_TARGET_DIR/release"
cargo +1.88.0 build --offline --locked --manifest-path ../derive/Cargo.toml --release --bins
cargo +1.88.0 test --offline --locked --manifest-path ../derive/Cargo.toml --release --bin investigate -- --nocapture
for study in extend controls planning lexical;do
  name="$study"
  if [ "$name" = extend ]; then name=chain; fi
  python3 -B "$study.py" >"$out/$name.json"
  cmp "$out/$name.json" "results/$name.json"
done
echo 'INVENT development replay matched'
