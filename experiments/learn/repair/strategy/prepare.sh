#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")"
: "${WORK:?fresh directory required}"
GAME=${GAME:-$HOME/chris-source/knotrail-zero/src/game.rs}
cp "$GAME" "$WORK/game.rs"
echo "7ead1dd1f83dae3dad1311c9b979bdee8da30efd6e8693b11ac2eb013b65a54a  $WORK/game.rs" |shasum -a 256 -c -
cp endgames.rs "$WORK/"
rustc +1.88.0 --edition=2021 -O "$WORK/endgames.rs" -o "$WORK/offline"
"$WORK/offline" >"$WORK/roots.txt" 2>"$WORK/search.txt"
