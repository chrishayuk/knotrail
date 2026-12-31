#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")"
export CARGO_TARGET_DIR=${CARGO_TARGET_DIR:-$(mktemp -d)}
cargo +1.88.0 build --release --locked --offline --manifest-path ../invent-control/Cargo.toml --bin scale
cargo +1.88.0 build --release --locked --offline --bin locality
d=$(mktemp -d)
pin=$("$CARGO_TARGET_DIR/release/scale" fit "$d/base.db" 100000 300000 | python3 -c 'import json,sys;print(json.load(sys.stdin)["pin"])')
test "$pin" = 7b06fc31aa4f26f819c15dfa2688d824b9523495ee1bcb0cf73c0d3d37f285f2
"$CARGO_TARGET_DIR/release/locality" "$d/base.db" "$pin"
