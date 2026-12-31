#!/bin/sh
# No access to any consumer during the default run.
set -eu
unset PYTHONOPTIMIZE
cd "$(dirname "$0")"
out=$(mktemp -d "${TMPDIR:-/tmp}/learn-intake.XXXXXXXX")
echo "Local comparisons in $out"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$out/target}"
cargo +1.88.0 run --release --locked --offline --bin paired-evidence <evidence.json >"$out/matched.json"
cmp matched.json "$out/matched.json"
cargo +1.88.0 build --release --locked --offline --manifest-path ../derive/Cargo.toml --bin learn-context
python3 -B verify_priority.py "$CARGO_TARGET_DIR/release/learn-context" >"$out/priority.json"
cmp priority.json "$out/priority.json"
python3 - <<'PY'
import json, hashlib
from pathlib import Path
s=json.loads(Path("summary.json").read_bytes())
assert hashlib.sha256(Path("evidence.json").read_bytes()).hexdigest()==s["pairs_sha256"]
r=json.loads(Path("matched.json").read_bytes())
assert len(r)==8 and all(x["permutation_refused"] for x in r.values())
assert sum(x["matched"]["scored_pairs"] for x in r.values())==3496
PY
if [ "$#" -ge 1 ]; then
    python3 -B audit.py "$1" --pairs "$out/evidence.json" >"$out/summary.json"
    cmp summary.json "$out/summary.json"
    cmp evidence.json "$out/evidence.json"
fi
if [ "$#" -ge 2 ]; then
    python3 -B context_intake.py "$2" >"$out/contexts.json"
    cmp contexts.json "$out/contexts.json"
fi
