#!/bin/sh
# Run from any directory after caching the lab dependencies.
set -eu
cd "$(dirname "$0")"
out=$(mktemp -d "${TMPDIR:-/tmp}/learn-discovery.XXXXXXXX")
echo "Writing evidence to $out"
lab() {
    binary=$1
    shift
    cargo +1.88.0 run --quiet --locked --offline --release --bin "$binary" -- "$@"
}
lab discovery audit > "$out/audit.json"
lab discovery paired > "$out/paired.json"
cmp "$out/paired.json" reports/discovery/paired.json
lab discovery promotion > "$out/promotion.json"
python3 -B promotion.py < "$out/promotion.json" > "$out/summary.json"
cmp "$out/summary.json" reports/discovery/promotion.json
pin=$(lab selective write "$out/model")
lab selective verify "$out/model" "$pin" > "$out/express.json"
cmp "$out/express.json" reports/discovery/express.json
python3 - "$out/audit.json" <<'PY'
import json,sys
with open(sys.argv[1]) as f:
    audit=json.load(f)
for timing in ('timing','context-timing'):
    with open('reports/discovery/'+timing+'.json') as f:
        recorded=json.load(f)
    if any(recorded[k]!=v for k,v in audit.items()):
        raise ValueError("Scheduler evidence differs")
print(audit['schedules'], "schedules and", audit['rules'], "positions per index")
PY
