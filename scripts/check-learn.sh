#!/bin/sh
# Run after fetching the two locked manifests. No external fixtures needed.
set -eu
cd "$(dirname "$0")/.."
export CARGO_NET_OFFLINE=true
for dir in crates/knotrail-learn experiments/learn; do
    (
        cd "$dir"
        cargo fmt --check
        cargo test --locked
        cargo clippy --locked --all-targets -- -D warnings
    )
done
(
    cd crates/knotrail-learn
    cargo run --locked --example discovery
    RUSTDOCFLAGS="-D warnings" cargo doc --locked --no-deps
    cargo package --locked --allow-dirty
)
python3 - <<'PY'
import json, subprocess

def manifest(path):
    metadata = json.loads(subprocess.check_output([
        "cargo", "metadata", "--locked", "--no-deps", "--format-version", "1",
        "--manifest-path", path,
    ]))
    return next(p for p in metadata["packages"] if p["manifest_path"].endswith("/" + path)
                and p["name"] in ("knotrail", "knotrail-learn"))

core = manifest("Cargo.toml")
learn = manifest("crates/knotrail-learn/Cargo.toml")
if any(d["name"] == learn["name"] for d in core["dependencies"]):
    raise SystemExit("Core must remain independent of Learn")
engine, = [d for d in learn["dependencies"] if d["name"] == core["name"]]
if engine["req"] != "=0.11.0" or not (engine["source"] or "").startswith("registry+"):
    raise SystemExit("Requalify the public Knotrail dependency before changing it")
PY
