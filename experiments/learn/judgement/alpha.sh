#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")"
out=$(mktemp -d)
echo "Temporary fixtures in $out" >&2
a=$(cd ../../../crates/knotrail-learn && pwd)
export CARGO_TARGET_DIR=${CARGO_TARGET_DIR:-$out/build}
(cd ../../.. && shasum -a 256 -c experiments/learn/control/alpha.sha256)
cargo +1.88.0 test --manifest-path "$a/Cargo.toml" --locked --offline --release >"$out/log"
grep 'test result' "$out/log"
l=${LEXICAL:-/private/tmp/qlm-lexical-independent/scripts/qualify/permissions}
z=${ZERO:-$HOME/chris-source/knotrail-zero/work/foundation-learn/work/learn-alpha-008}
bash "$l/alpha.sh" "$a" "$out/lex" >"$out/lexical.log"
diff -u "$l/alpha.txt" "$out/lexical.log"
mkdir "$out/zero"
cp -R "$z/src" "$z/Cargo.lock" "$out/zero/"
sed "s|path = \".*\"|path = \"$a\"|" "$z/Cargo.toml" >"$out/zero/Cargo.toml"
cargo +1.88.0 build --release --manifest-path "$out/zero/Cargo.toml" --locked --offline
for i in 1 2; do
 for op in create revoke verify;do "$CARGO_TARGET_DIR/release/zero-qualification" "$op" "$out/$i.db";done >"$out/$i.log"
 diff -u "$z/expected.log" "$out/$i.log"
done
echo "Lexical and Zero receipts matched"
export BIN=${BIN:-/private/tmp/LEARN-INVENT-001/bin}
export PYTHONPATH=${REPLAY:-/private/tmp/LEARN-INVENT-010/research/experiments/learn/unify007}
sh ../conformance/run.sh >"$out/conformance.log"
for x in ../conformance/reference.txt "$out/conformance.log";do awk '/^create/{print $2,$3,$7,$8}' "$x" >"$out/$(basename "$x").pins";done
diff -u "$out/reference.txt.pins" "$out/conformance.log.pins"
cat "$out/conformance.log"
