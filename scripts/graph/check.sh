#!/bin/sh
# Standalone proof. No QLM workspace manifest or language crates in this copy.
set -eu
cd "$(dirname "$0")/../.."
cargo test --locked -p qlm-graph --all-features
cargo clippy --locked -p qlm-graph --all-features --all-targets -- -D warnings
cargo run --locked -p qlm-graph --all-features --example grid -- 1024
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
cp -R crates/qlm-graph "$tmp/graph"
cp Cargo.lock "$tmp/graph/"
cd "$tmp/graph"
cargo tree --all-features --prefix none >"$tmp/dependencies"
if grep '^qlm-' "$tmp/dependencies" | grep -v '^qlm-graph ' ; then exit 1; fi
cargo test --locked --all-features
cargo run --locked --example circuit
cargo run --locked --example grid --all-features
