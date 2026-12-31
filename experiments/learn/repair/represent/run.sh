#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")"
export WORK=$(mktemp -d)
export CARGO_TARGET_DIR=${CARGO_TARGET_DIR:-$(mktemp -d)}
export PRIOR=${PRIOR:-$HOME/chris-source/knotrail-learn-qualification/LEARN-INVENT-REPAIR-033-048}
echo "$WORK"
(cd "$PRIOR" && shasum -a 256 -c SHA256SUMS >"$WORK/prior.log")
cargo +1.88.0 build --release --offline --locked --bin addresses --bin strategy --bin concordance --bin conditions --bin obligations
python3 -B ../justify/regression.py
time bash prepare.sh
time python3 -B run.py
python3 -B exhibit.py
