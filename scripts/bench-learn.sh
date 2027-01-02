#!/bin/sh
# Reproduce the scientific baseline separately from timing and contract tests.
set -eu
cd "$(dirname "$0")/../experiments/learn"
export CARGO_NET_OFFLINE=true
out=$(mktemp -d "${TMPDIR:-/tmp}/learn-reports.XXXXXXXX")
echo "Writing reports to $out"
cargo run --quiet --locked --release --bin native -- science 167 4096 > "$out/native.json"
cargo run --quiet --locked --release --bin cumulative > "$out/cumulative.json"
cmp reports/native.json "$out/native.json"
python3 - "$out/cumulative.json" <<'PY'
import hashlib, json, sys
from pathlib import Path

raw = Path(sys.argv[1]).read_bytes()
report = json.loads(raw)
expected = Path("reports/cumulative.sha256").read_text().split()[0]
print("Arm          Exact panels   Certificates   Candidates   Teacher queries")
for arm in dict.fromkeys(row["arm"] for row in report["summary"]):
    rows = [r for r in report["summary"] if r["arm"] == arm]
    totals = [sum(row[k] for row in rows) for k in ("exact", "certificates", "trials", "queries")]
    print(f"{arm:12} {totals[0]:12} {totals[1]:14} {totals[2]:12} {totals[3]:17}")
if hashlib.sha256(raw).hexdigest() != expected:
    raise SystemExit("Cumulative results changed. Review the staged evidence before updating the baseline.")
PY
