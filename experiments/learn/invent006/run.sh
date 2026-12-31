#!/bin/sh
set -eu
unset PYTHONOPTIMIZE
cd "$(dirname "$0")"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$(mktemp -d)}"
work=$(mktemp -d "${TMPDIR:-/tmp}/inv6.XXXXXXXX")
echo "Replaying under $work"
engineering="${ENGINEERING:-../../../engineering}"
input="${INPUT_MODELS:-../../../inputs}"
cargo +1.88.0 build --manifest-path ../derive/Cargo.toml --release --locked --offline --bin transition --bin invent --bin lifetime --bin consolidate
cargo +1.88.0 test --manifest-path ../derive/Cargo.toml --release --locked --offline --bin lifetime --bin transition
cargo +1.88.0 build --manifest-path "$engineering/experiments/learn/inspection/Cargo.toml" --release --locked --offline
bin="$CARGO_TARGET_DIR/release"
python3 -B native.py "$bin" "$work/terms" >"$work/native.json"
"$bin/lifetime" <"$work/native.json" >"$work/demand.json"
python3 -B futures.py "$bin" "$input" "$work/paired" >"$work/futures.json"
python3 -B offspring.py "$bin/transition" "$work/paired" "$work/futures.json" >"$work/offspring.json"
for mode in early transfer plain project; do
  case "$mode" in plain) name=three;; project) name=gates;; *) name=$mode;; esac
  python3 -B gates.py "$bin/transition" "$work/$mode" "$mode" >"$work/$name.json"
done
for name in native demand futures offspring early transfer three gates; do
   cmp "$work/$name.json" "results/$name.json"
   echo "$name matched"
done
if test -n "${ORGANISE:-}"; then
  python3 -B organise.py "$ORGANISE" >"$work/organise.json"
  cmp results/organise.json "$work/organise.json"
  echo "ORGANISE matched"
fi
