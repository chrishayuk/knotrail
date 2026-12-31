#!/bin/sh
set -eu
unset PYTHONOPTIMIZE
cd "$(dirname "$0")"
out=$(mktemp -d "${TMPDIR:-/tmp}/learn-inquiry.XXXXXXXX")
echo "Replay outputs in $out"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$out/target}"
export BIN="$CARGO_TARGET_DIR/release"
cargo +1.88.0 build --locked --offline --manifest-path ../derive/Cargo.toml --release --bins
../campaign/check.sh
for pair in 'derive learn-derive' 'structure learn-structure' 'context learn-context'; do
  testname=${pair% *}
  suffix=_$testname
  if [ "$testname" = derive ]; then suffix=''; fi
  python3 -B "../derive/verify$suffix.py" "$BIN/${pair#* }" >"$out/$testname.json"
done
for run in investigate qualification challenge discovery; do
  python3 -B "$run.py" >"$out/$run.json"
  if [ "${1:-}" != '--generate' ]; then
    cmp "$out/$run.json" "results/$run.json"
  fi
done
python3 -B check.py "$out"
