#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")"
export WORK=$(mktemp -d)
export CARGO_TARGET_DIR=${CARGO_TARGET_DIR:-$(mktemp -d)}
export LEX=${LEX:-/private/tmp/qlm-lex-learn-20261231}
echo "$WORK"
shasum -a 256 -c frozen.sha256
(cd "$LEX" && shasum -a 256 -c SHA256SUMS)
cargo +1.88.0 build --offline --release --locked --bin conditions --bin strategy --bin obligations
cargo +1.88.0 test --offline --release --locked --bin strategy --bin conditions --bin obligations
python3 -B regression.py
time bash prepare.sh
time python3 -B run.py
