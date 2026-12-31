#!/bin/sh
set -eu
cd "$(dirname "$0")"
base="$(mktemp -d "${TMPDIR:-/tmp}/learn-trust.XXXXXXXX")"
trap 'rm -f "$base/head" "$base/reader" "$base/report" "$base/db" "$base/db-wal" "$base/db-shm" "$base/db-journal"; rmdir "$base"' EXIT
db=${1:-$base/db}
test ! -e "$db" || { echo 'Specify a fresh database path' >&2; exit 1; }
cargo test --offline --locked --release
cargo build --offline --locked --release --bins --examples
dir=${CARGO_TARGET_DIR:-target}/release
"$dir/learn-trust" build "$db" >"$base/head"
cmp results/head.txt "$base/head"
head=$(cat "$base/head")
"$dir/learn-trust" replay "$db" "$head" >"$base/report"
cmp results/report.json "$base/report"
"$dir/examples/consumer" "$db" "$head" 12242 12 >"$base/reader"
cmp results/consumer.txt "$base/reader"
if "$dir/learn-trust" replay "$db" stale >/dev/null 2>&1; then
    echo 'Unexpected stale replay success' >&2
    exit 1
fi
echo "Verified trust and suppressed branches, primary head $head"
