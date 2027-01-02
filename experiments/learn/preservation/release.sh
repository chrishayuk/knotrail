#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")"
export CARGO_TARGET_DIR=${CARGO_TARGET_DIR:-$(mktemp -d)}
bash ../judgement/alpha.sh
cargo +1.88.0 test --release --offline --locked --manifest-path ../publication/Cargo.toml
for i in {1..9};do
cargo +1.88.0 test --release --offline --locked --manifest-path ../publication/Cargo.toml --test publication process_interruption_and_cold_reconstruction -- --exact
done
