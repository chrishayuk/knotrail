#!/bin/sh
# Optional path to the derived cross-consumer fixture. All native work runs without it.
set -eu
out=$(mktemp -d "${TMPDIR:-/tmp}/learn-novel.XXXXXXXX")
echo "Writing evidence to $out"
if [ "$#" -gt 0 ]; then
    python3 -B "$(dirname "$0")/transfer.py" "$1" > "$out/transfer.json"
    cmp "$out/transfer.json" "$(dirname "$0")/reports/novel/transfer.json"
fi
cd "$(dirname "$0")"
python3 -B novel.py > "$out/science.json"
cmp "$out/science.json" reports/novel/science.json
python3 -B join.py > "$out/join.json"
cmp "$out/join.json" reports/novel/join.json
