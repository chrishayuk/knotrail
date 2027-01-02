#!/bin/sh
set -eu
cd "$(dirname "$0")/.."
cargo fmt --all --check
cargo fmt --manifest-path qualify/larql/Cargo.toml --check
cargo fmt --manifest-path convert/Cargo.toml --check
cargo clippy --workspace --locked --all-targets --all-features -- -D warnings
# Some lints fire only without features, or only for one target.
cargo clippy --locked -p knotrail --all-targets --no-default-features -- -D warnings
cargo test --locked -p knotrail --no-default-features
for feature in digest query sqlite ordered2 compute dense; do
  cargo clippy --locked -p knotrail --lib --features "$feature" -- -D warnings
  cargo test --locked -p knotrail --features "$feature"
done
cargo test --workspace --locked --all-features
# The converter is outside the workspace, since it builds version 0.8.0 as well.
cargo clippy --locked --manifest-path convert/Cargo.toml --all-targets -- -D warnings
cargo test --locked --manifest-path convert/Cargo.toml
RUSTDOCFLAGS="-D warnings" cargo doc --locked --no-deps --all-features --workspace
cargo run --locked -p knotrail --example circuit
cargo run --locked -p knotrail --example arrivals
cargo run --locked -p knotrail --example round
cargo run --locked -p knotrail --example branches --all-features -- 1000
cargo run --locked -p knotrail --example incremental --all-features
cargo run --locked -p knotrail --example learning --all-features
cargo run --locked -p knotrail --example supply_chain --all-features
cargo run --locked -p knotrail --example approvals --all-features
cargo run --locked -p knotrail --example bill --features compute
cargo run --locked -p knotrail --example budgets --all-features
cargo run --locked -p knotrail --example vote --all-features
cargo run --locked -p knotrail --example audit --all-features
cargo run --locked -p knotrail --example clinics --all-features
cargo run --locked -p knotrail --example blockers --all-features
cargo run --locked -p knotrail --example propagation --all-features -- 100
cargo run --locked -p knotrail --example isolated --all-features -- 100
cargo run --locked -p knotrail --example isolated --all-features -- 100 stops
cargo run --locked -p knotrail --example memory --all-features -- 1000
cargo run --locked -p knotrail --example memory --all-features -- 1000 10
cargo run --locked -p knotrail --example ceiling --all-features -- 10000 4
cargo run --locked -p knotrail --example limits --all-features -- 4 3 40 8
cargo run --locked -p knotrail --example totals --all-features -- 20 40 20000
cargo run --locked -p knotrail --example rates --all-features -- 1000 100
cargo run --locked -p knotrail --example saving --all-features -- 100 10
cargo run --locked -p knotrail --example scale --all-features -- synthetic 1000
cargo run --locked -p knotrail --example trials --all-features -- 1000
cargo run --locked -p knotrail --example visit --all-features -- 2000
outgrown=$(mktemp -d)
cargo run --locked -p knotrail --example outgrown --all-features -- build "$outgrown/graph" 2000
cargo run --locked -p knotrail --example outgrown --all-features -- edit "$outgrown/graph" 20 >"$outgrown/published"
cargo run --locked -p knotrail --example outgrown --all-features -- read "$outgrown/graph"
cargo run --locked -p knotrail --example outgrown --all-features -- check "$outgrown/graph" "$(sed -n 's/^published 20 //p' "$outgrown/published")"
cargo run --locked -p knotrail --example outgrown --all-features -- audit "$outgrown/graph"
rm -r "$outgrown"
cargo run --locked -p knotrail --all-features --example substitute
test "$(cargo tree -p knotrail --locked --no-default-features --edges no-dev --prefix none | wc -l | tr -d ' ')" = 1
# In a variable, so that a failing cargo tree fails the check and is not read as no match.
tree=$(cargo tree --locked --workspace --all-features --prefix none)
if printf '%s\n' "$tree" | grep '^qlm-'; then exit 1; fi
python3 scripts/check-ui.py
python3 scripts/check-docs.py
python3 scripts/check-causes.py
python3 scripts/check-log.py
python3 scripts/read-log.py tests/data/session-4.db > /dev/null
python3 scripts/read-log-refuses.py tests/data/session-4.db
forged=$(mktemp -d)
KNOTRAIL_FORGED="$forged" python3 scripts/check-ordered2.py
KNOTRAIL_FORGED="$forged" cargo test --locked -p knotrail --features ordered2 --test pinned -- --ignored
rm -r "$forged"
# Each of two implementations of the dense form reads what the other one wrote.
exchanged=$(mktemp -d)
python3 scripts/make-dense.py "$exchanged"
KNOTRAIL_DENSE="$exchanged" cargo test --locked -p knotrail --all-features --lib -- --ignored packs_of_another_writer
python3 scripts/check-dense.py "$exchanged/rust" --flips 200
python3 scripts/check-lists.py
rm -r "$exchanged"
repositories=$(mktemp -d)
KNOTRAIL_REPOSITORIES="$repositories" cargo test --locked -p knotrail --all-features --test storage_histories
python3 scripts/check-repositories.py "$repositories"
rm -r "$repositories"
cargo run --locked -p knotrail --example recipes
python3 scripts/grid-tour.py
python3 scripts/live-tours.py
python3 scripts/operations.py
