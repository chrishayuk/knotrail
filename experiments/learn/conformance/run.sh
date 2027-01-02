#!/bin/sh
set -eu
cd "$(dirname "$0")"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$(mktemp -d)}"
export PYTHONDONTWRITEBYTECODE=1
cargo +1.88.0 build --locked --offline --release
client=$CARGO_TARGET_DIR/release/learn-route-client
export INVENT="$BIN/invent"
work=$(mktemp -d)
echo "Disposable databases in $work" >&2
python3 -c 'import replay,sys; replay.acquire(sys.argv[1])' "$work/maths"
for k in maths lexical game; do
 "$client" create "$work/$k" "$k" 1 1
 "$client" read "$work/$k" "$k" 3
done
for n in 100 1000 10000 100000; do
 "$client" create "$work/$n" game "$n" 1000
 "$client" read "$work/$n" game 5
done
"$client" create "$work/sequential" game 1000 1
"$client" read "$work/sequential" game 5
